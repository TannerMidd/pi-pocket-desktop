//! Gallery View source sub-view (P-236, mirrors `web/sheets/gallery-update.js` `GallerySourceSheet`).

use pp_protocol::types::{GallerySource, GallerySourceFile};
use rune::{Cursor, El, ScrollSpec, Tx, col, el, row, text};
use rune_kit::{Kit, headless};

use crate::app_state::DesktopState;
use crate::theme_kit::{PocketScrollBar, PocketTokens};
use crate::ui::icons;
use crate::ui::sheets_settings::widgets::kit_focus_ring;
use crate::worker::BackendCommand;

use super::gallery_state::format_bytes;
use super::widgets::{
    badge_pill, badge_pill_icon, secondary_button, secondary_icon_button, wrapped_text,
};

/// Renders the Gallery View source sub-view inside the Extensions modal body.
pub(super) fn render_source_view(s: &DesktopState, k: &Kit, t: &PocketTokens) -> El {
    let entry_name = s.gallery_ui.source_open.as_deref().unwrap_or("extension");

    let heading = s
        .gallery_ui
        .source_data
        .as_ref()
        .map(|src| {
            let title = if src.title.trim().is_empty() {
                src.name.as_str()
            } else {
                src.title.as_str()
            };
            format!("Source: {title}")
        })
        .unwrap_or_else(|| format!("Source: {entry_name}"));

    let name_reload = entry_name.to_string();
    let back_btn =
        secondary_icon_button("gal-source-back", &icons::BACK, 13.5, "Back", k, t, |st| {
            st.gallery_ui.close_source();
        });
    let reload_btn = secondary_icon_button(
        "gal-source-reload",
        &icons::RELOAD,
        13.0,
        "Reload",
        k,
        t,
        move |st| {
            st.gallery_ui.open_source(name_reload.clone());
            st.send_command(BackendCommand::LoadGallerySource {
                name: name_reload.clone(),
            });
        },
    );

    let top_bar = row()
        .key("gal-source-topbar")
        .w_full()
        .px(28.0)
        .py(14.0)
        .gap(12.0)
        .items_center()
        .border_sides([0.0, 0.0, 1.0, 0.0], t.hair)
        .child(back_btn)
        .child(
            text(heading)
                .font(k.ty.ui_medium)
                .color(t.text)
                .truncate()
                .grow(1.0),
        )
        .child(reload_btn);

    let mut content = col()
        .key("gal-source-content")
        .w_full()
        .min_w(0.0)
        .px(28.0)
        .py(24.0)
        .gap(16.0);

    if let Some(err) = s
        .gallery_ui
        .source_error
        .as_deref()
        .filter(|e| !e.trim().is_empty())
    {
        let retry_name = entry_name.to_string();
        content = content.child(
            col()
                .key("gal-source-error")
                .w_full()
                .min_w(0.0)
                .padding(11.0)
                .gap(8.0)
                .radius(k.ext::<pp_design::DesignTokens>().radius.card)
                .fill(t.err_soft)
                .border(1.0, t.err.alpha(0.45))
                .child(
                    text("Could not load source")
                        .font(k.ty.small_medium)
                        .color(t.err),
                )
                .child(wrapped_text(err, k.ty.small, t.err))
                .child(row().items_center().child(secondary_button(
                    "gal-source-retry",
                    "Try again",
                    k,
                    t,
                    move |st| {
                        st.gallery_ui.open_source(retry_name.clone());
                        st.send_command(BackendCommand::LoadGallerySource {
                            name: retry_name.clone(),
                        });
                    },
                ))),
        );
    } else if s.gallery_ui.source_loading && s.gallery_ui.source_data.is_none() {
        content = content.child(
            col()
                .key("gal-source-loading")
                .w_full()
                .py(48.0)
                .center()
                .gap(6.0)
                .child(
                    text("Getting its files…")
                        .font(k.ty.ui_medium)
                        .color(t.muted),
                ),
        );
    } else if let Some(src) = s.gallery_ui.source_data.as_ref() {
        content = render_source_files(content, src, k, t);
    }

    col()
        .key("gal-source-view")
        .w_full()
        .h(700.0)
        .shrink()
        .min_h(0.0)
        .child(top_bar)
        .child(
            col()
                .key("gal-source-scroll")
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .scroll(ScrollSpec::default())
                .child(content)
                .pocket_scroll_bar(k),
        )
}

fn render_source_files(mut container: El, src: &GallerySource, k: &Kit, t: &PocketTokens) -> El {
    let provenance_note = if src.from.eq_ignore_ascii_case("installed") {
        "Installed files."
    } else {
        "Verified against pinned hashes. Not installed."
    };

    container = container
        .child(wrapped_text(provenance_note, k.ty.small, t.muted).key("gal-source-provenance"));

    if src.files.is_empty() {
        return container.child(
            col().w_full().py(24.0).center().child(
                text("No files in this entry.")
                    .font(k.ty.small)
                    .color(t.muted),
            ),
        );
    }

    for (idx, file) in src.files.iter().enumerate() {
        container = container.child(render_source_file_section(file, idx, k, t));
    }

    container
}

fn render_source_file_section(
    file: &GallerySourceFile,
    idx: usize,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    const MAX_SOURCE_LINES: usize = 600;

    let status_badge = if file.missing {
        badge_pill("missing", t.err, t.err_soft, k, t)
    } else if file.pinned {
        badge_pill_icon(&icons::CHECK, 12.0, "pinned", t.ok, t.ok_soft, k, t)
    } else {
        badge_pill("changed", t.warn, t.warn_soft, k, t)
    };

    let mut header = row()
        .w_full()
        .min_w(0.0)
        .gap(8.0)
        .items_center()
        .flex_wrap()
        .child(
            text(&file.name)
                .font(k.ty.mono)
                .color(t.text)
                .truncate()
                .grow(1.0),
        )
        .child(
            text(format_bytes(file.size))
                .font(k.ty.small)
                .color(t.muted),
        )
        .child(status_badge);

    if file.binary {
        header = header.child(badge_pill("binary", t.muted, t.well, k, t));
    }

    if let Some(code) = file.text.as_deref() {
        let copy_code = code.to_string();
        let copy_name = file.name.clone();
        let copy_visual = row()
            .key(format!("gal-source-copy-{idx}"))
            .min_w(24.0)
            .min_h(24.0)
            .px(8.0)
            .py(4.0)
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
                .label(format!("Copy {copy_name}"))
                .press_on_return(true)
                .on_press(move |st: &mut DesktopState, tx: &mut Tx| {
                    tx.copy(copy_code.clone());
                    st.app.push_notice("info", format!("Copied {copy_name}."));
                })
                .build();
        header = header.child(copy_btn);
    }

    let mut section = col()
        .key(format!("gal-source-file-{idx}"))
        .w_full()
        .min_w(0.0)
        .padding(12.0)
        .gap(8.0)
        .radius(k.ext::<pp_design::DesignTokens>().radius.card)
        .fill(t.card)
        .border(1.0, t.hair_strong)
        .child(header);

    if let Some(code) = file.text.as_deref() {
        let total_lines = code.lines().count();
        let shown = if total_lines > MAX_SOURCE_LINES {
            let mut out: String = code
                .lines()
                .take(MAX_SOURCE_LINES)
                .collect::<Vec<_>>()
                .join("\n");
            out.push_str(&format!(
                "\n… {} more lines omitted",
                total_lines - MAX_SOURCE_LINES
            ));
            out
        } else {
            code.to_string()
        };

        section = section.child(
            col()
                .key(format!("gal-source-code-{idx}"))
                .w_full()
                .min_w(0.0)
                .max_h(320.0)
                .padding(10.0)
                .radius(t.r_row)
                .fill(t.desk)
                .border(1.0, t.hair)
                .scroll(ScrollSpec::default())
                .child(
                    el().w_full()
                        .min_w(0.0)
                        .child(text(shown).font(k.ty.mono).color(t.body).wrap()),
                )
                .pocket_scroll_bar(k),
        );
    } else if file.binary {
        section = section.child(wrapped_text(
            "Binary file (preview not shown).",
            k.ty.small,
            t.muted,
        ));
    } else if file.missing {
        section = section.child(wrapped_text("File is missing on disk.", k.ty.small, t.err));
    }

    section
}
