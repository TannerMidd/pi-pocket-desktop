use pp_protocol::types::{
    GalleryInstalledItem, GalleryUpdatePreview,
};
use pp_state::AppAction;
use rune::{Color, El, ScrollSpec, col, row, text};
use rune_kit::Kit;
use serde_json::Value;

use crate::app_state::DesktopState;
use crate::theme_kit::{PocketScrollBar, PocketTokens};
use crate::ui::icons;

use super::widgets::{wrapped_text, badge_pill, primary_icon_button, secondary_button, secondary_icon_button};

// ---------------------------------------------------------------------------
// Tab 2: Updates & Diff Preview
// ---------------------------------------------------------------------------

pub(super) fn render_updates_tab(s: &DesktopState, k: &Kit, t: &PocketTokens) -> El {
    let updatable: Vec<&GalleryInstalledItem> = s
        .app
        .gallery_index
        .as_ref()
        .map(|g| {
            g.installed
                .iter()
                .filter(|item| item.update.is_some())
                .collect()
        })
        .unwrap_or_default();

    let mut inner = col().w_full().px(28.0).py(24.0).gap(16.0);

    if updatable.is_empty() {
        inner = inner.child(
            col()
                .w_full()
                .py(56.0)
                .center()
                .gap(10.0)
                .child(
                    text("All installed gallery items are up to date")
                        .font(k.ty.ui_medium)
                        .color(t.text),
                )
                .child(
                    text("Refresh the gallery index to check for newer commits or versions.")
                        .font(k.ty.small)
                        .color(t.muted),
                )
                .child(secondary_icon_button(
                    "gal-updates-refresh",
                    &icons::RELOAD,
                    13.5,
                    "Check for updates",
                    k,
                    t,
                    |st| {
                        st.dispatch(AppAction::LoadGallery { refresh: true });
                    },
                )),
        );
    } else {
        for item in &updatable {
            let matching_preview = s
                .app
                .gallery_update_preview
                .as_ref()
                .filter(|p| p.name == item.name);
            inner = inner.child(render_update_item_card(item, matching_preview, k, t));
        }
    }

    // If a preview is open for an item not currently in `updatable`, still render it cleanly.
    if let Some(preview) = s.app.gallery_update_preview.as_ref()
        && !updatable.iter().any(|item| item.name == preview.name)
    {
        inner = inner.child(render_update_diff_panel(preview, k, t));
    }

    col()
        .key("ext-updates-tab")
        .w_full()
        .h(700.0)
        .shrink()
        .min_h(0.0)
        .child(
            col()
                .key("ext-updates-scroll")
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .scroll(ScrollSpec::default())
                .child(inner)
                .pocket_scroll_bar(k),
        )
}

fn render_update_item_card(
    item: &GalleryInstalledItem,
    preview: Option<&GalleryUpdatePreview>,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let display_title = if item.title.trim().is_empty() {
        item.name.as_str()
    } else {
        item.title.as_str()
    };

    let next_version = item
        .update
        .as_ref()
        .and_then(|u| u.get("version").and_then(Value::as_str))
        .unwrap_or("latest");
    let version_pill = {
        let mut pill = row()
            .px(7.0)
            .py(2.0)
            .gap(4.0)
            .items_center()
            .radius(t.r_pill)
            .fill(t.warn_soft);
        if !item.version.trim().is_empty() {
            pill = pill.child(text(&item.version).font(k.ty.small_medium).color(t.warn));
        }
        pill.child(icons::svg(&icons::ARROW_RIGHT, 11.5, t.warn))
            .child(text(next_version).font(k.ty.small_medium).color(t.warn))
    };
    let update_pin = preview
        .and_then(|p| p.to.get("pin").and_then(Value::as_str))
        .or_else(|| {
            item.update
                .as_ref()
                .and_then(|u| u.get("pin").and_then(Value::as_str))
        })
        .unwrap_or("")
        .to_string();
    let update_enabled = preview
        .map(|p| p.enabled)
        .or(item.enabled)
        .unwrap_or(false);

    let name_preview = item.name.clone();
    let name_apply = item.name.clone();
    let pin_apply = update_pin.clone();

    let mut card = col()
        .key(format!("gal-update-card-{}", item.name))
        .w_full()
        .min_w(0.0)
        .padding(18.0)
        .gap(12.0)
        .radius(t.r_card)
        .fill(t.card)
        .border(1.0, t.hair_strong)
        .child(
            row()
                .w_full()
                .gap(10.0)
                .items_center()
                .justify_between()
                .child(
                    col()
                        .grow(1.0)
                        .min_w(0.0)
                        .gap(4.0)
                        .child(
                            row()
                                .gap(8.0)
                                .items_center()
                                .child(
                                    text(display_title)
                                        .font(k.ty.ui_medium)
                                        .color(t.text)
                                        .truncate(),
                                )
                                .child(badge_pill(&item.kind, t.link, t.well, k, t))
                                .child(version_pill),
                        )
                        .child(
                            row()
                                .gap(6.0)
                                .items_center()
                                .child(text(&item.name).font(k.ty.mono).color(t.faint).truncate())
                                .child(badge_pill(
                                    if update_enabled { "On" } else { "Off" },
                                    if update_enabled { t.ok } else { t.muted },
                                    if update_enabled { t.ok_soft } else { t.well },
                                    k,
                                    t,
                                )),
                        ),
                )
                .child(
                    row()
                        .gap(6.0)
                        .items_center()
                        .child(secondary_icon_button(
                            format!("gal-preview-{}", item.name),
                            &icons::DIFF,
                            13.0,
                            "Preview diff",
                            k,
                            t,
                            move |st| {
                                st.dispatch(AppAction::GalleryPreviewUpdate(name_preview.clone()));
                            },
                        ))
                        .child(primary_icon_button(
                            format!("gal-apply-{}", item.name),
                            &icons::CHECK,
                            13.0,
                            "Apply update",
                            k,
                            t,
                            move |st| {
                                st.app.gallery_update_preview = None;
                                st.dispatch(AppAction::GalleryApplyUpdate {
                                    name: name_apply.clone(),
                                    pin: pin_apply.clone(),
                                    enabled: update_enabled,
                                });
                            },
                        )),
                ),
        );

    if let Some(revoked) = item.revoked.as_deref().filter(|r| !r.trim().is_empty()) {
        card = card.child(
            col()
                .w_full()
                .padding(8.0)
                .gap(3.0)
                .radius(t.r_row)
                .fill(t.err_soft)
                .border(1.0, t.err.alpha(0.45))
                .child(
                    text("Installed version revoked")
                        .font(k.ty.small_medium)
                        .color(t.err),
                )
                .child(wrapped_text(revoked, k.ty.small, t.err)),
        );
    }

    if let Some(prev) = preview {
        card = card.child(render_update_diff_panel(prev, k, t));
    }

    card
}

fn render_update_diff_panel(
    preview: &GalleryUpdatePreview,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    const MAX_DIFF_LINES: usize = 350;
    let total_lines = preview.diff.lines().count();
    let mut lines_col = col().w_full().padding(8.0).gap(1.0);

    if preview.diff.trim().is_empty() {
        lines_col = lines_col.child(
            text("No textual diff changes to display.")
                .font(k.ty.mono)
                .color(t.muted),
        );
    } else {
        for (idx, line) in preview.diff.lines().take(MAX_DIFF_LINES).enumerate() {
            let (fg, bg) = if line.starts_with("+++") || line.starts_with("---") {
                (t.muted, Color::TRANSPARENT)
            } else if line.starts_with("@@") {
                (t.link, t.link.alpha(0.10))
            } else if line.starts_with('+') {
                (t.ok, t.ok.alpha(0.11))
            } else if line.starts_with('-') {
                (t.err, t.err.alpha(0.11))
            } else {
                (t.body, Color::TRANSPARENT)
            };

            lines_col = lines_col.child(
                col()
                    .key(format!("gal-diff-line-{}-{idx}", preview.name))
                    .w_full()
                    .min_w(0.0)
                    .px(6.0)
                    .py(1.0)
                    .radius(k.ext::<pp_design::DesignTokens>().radius.mark)
                    .fill(bg)
                    .child(text(line).font(k.ty.mono).color(fg).wrap()),
            );
        }
        if total_lines > MAX_DIFF_LINES {
            lines_col = lines_col.child(
                text(format!(
                    "… {} more diff lines omitted",
                    total_lines - MAX_DIFF_LINES
                ))
                .font(k.ty.small)
                .color(t.faint)
                .px(6.0)
                .pt(6.0),
            );
        }
    }

    let to_version = preview
        .to
        .get("version")
        .and_then(Value::as_str)
        .unwrap_or("latest");
    let pin = preview
        .to
        .get("pin")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let name_apply = preview.name.clone();
    let enabled = preview.enabled;

    col()
        .key(format!("gal-diff-panel-{}", preview.name))
        .w_full()
        .min_w(0.0)
        .gap(8.0)
        .padding(11.0)
        .radius(k.ext::<pp_design::DesignTokens>().radius.card)
        .fill(t.well)
        .border(1.0, t.hair_strong)
        .child(
            row()
                .w_full()
                .items_center()
                .justify_between()
                .gap(8.0)
                .child(
                    row()
                        .grow(1.0)
                        .min_w(0.0)
                        .gap(5.0)
                        .items_center()
                        .child(icons::svg(&icons::DIFF, 13.5, t.link))
                        .child(
                            text(format!("Update diff · {}", preview.name))
                                .font(k.ty.small_medium)
                                .color(t.text)
                                .truncate(),
                        )
                        .child(icons::svg(&icons::ARROW_RIGHT, 12.0, t.muted))
                        .child(
                            text(to_version)
                                .font(k.ty.mono)
                                .color(t.warn),
                        ),
                )
                .child(
                    row()
                        .gap(6.0)
                        .items_center()
                        .child(secondary_button(
                            format!("gal-preview-close-{}", preview.name),
                            "Hide diff",
                            k,
                            t,
                            |st| {
                                st.app.gallery_update_preview = None;
                            },
                        ))
                        .child(primary_icon_button(
                            format!("gal-preview-apply-{}", preview.name),
                            &icons::CHECK,
                            13.0,
                            "Apply update",
                            k,
                            t,
                            move |st| {
                                st.app.gallery_update_preview = None;
                                st.dispatch(AppAction::GalleryApplyUpdate {
                                    name: name_apply.clone(),
                                    pin: pin.clone(),
                                    enabled,
                                });
                            },
                        )),
                ),
        )
        .child(
            col()
                .key(format!("gal-diff-scroll-{}", preview.name))
                .w_full()
                .h(180.0)
                .min_h(0.0)
                .radius(t.r_row)
                .fill(t.desk)
                .border(1.0, t.hair)
                .scroll(ScrollSpec::default())
                .child(lines_col)
                .pocket_scroll_bar(k),
        )
}

