use pp_protocol::types::{GalleryEntry, GalleryIndexResponse};
use pp_state::{ActiveModal, AppAction, ThemeLook};
use rune::{El, ScrollSpec, col, row, text};
use rune_kit::{Kit, TextInput};
use serde_json::Value;

use crate::app_state::{DesktopState, has_extension_named};
use crate::theme_kit::{PocketScrollBar, PocketTokens};
use crate::ui::icons;
use crate::worker::BackendCommand;

use super::widgets::{
    badge_pill, badge_pill_icon, danger_icon_button, primary_button_disabled, primary_icon_button,
    secondary_button, secondary_button_disabled, secondary_icon_button,
    secondary_icon_button_disabled, wrapped_text,
};

// ---------------------------------------------------------------------------
// Shared Helpers (P-235 Review & P-238 Theme Look)
// ---------------------------------------------------------------------------

/// True when Plan mode (`plan.ts` / `pocket-plan`) is enabled on the server.
pub(super) fn plan_mode_available(s: &DesktopState) -> bool {
    has_extension_named(&s.app.server_meta.extensions, "plan")
        || s.app
            .extensions
            .as_ref()
            .is_some_and(|ext| ext.modules.iter().any(|m| m.file == "plan.ts" && m.enabled))
}

/// Starts an "Ask Pi to review" flow for an installed gallery drop-in (`web/sheets/gallery-entry.js:82-106`).
/// Refuses to start when Plan mode is off, so untrusted code is never reviewed without read-only mode.
pub(super) fn request_gallery_review(st: &mut DesktopState, name: String) {
    if !plan_mode_available(st) {
        st.app.push_notice(
            "error",
            "The review runs in plan mode, which is off: turn Plan mode on in Extensions first.",
        );
        return;
    }
    if st.gallery_ui.review_busy.is_some() {
        return;
    }
    st.gallery_ui.review_busy = Some(name.clone());
    st.send_command(BackendCommand::StartGalleryReview { name });
}

/// Returns `(usable, in_use)` for a gallery theme installed on the server.
pub(super) fn gallery_theme_look_state(s: &DesktopState, theme_id: &str) -> (bool, bool) {
    let Some(theme) = s.server_theme(theme_id) else {
        return (false, false);
    };
    let usable = theme.usable && (!theme.css.is_empty() || theme.has_palette());
    let in_use = if !theme.css.is_empty() {
        s.active_look_id() == theme_id
    } else {
        theme.has_palette() && s.theme_id == theme_id
    };
    (usable, in_use)
}

/// Applies an installed gallery theme as the active look (and/or palette if palette-only).
pub(super) fn apply_gallery_theme_look(st: &mut DesktopState, theme_id: &str) {
    let Some(theme) = st.server_theme(theme_id).cloned() else {
        return;
    };
    if !theme.usable {
        return;
    }
    if !theme.css.is_empty() {
        st.choose_server_look(theme_id);
    } else if theme.has_palette() {
        st.select_theme_id(theme_id);
    }
}

fn is_owner_or_local(s: &DesktopState) -> bool {
    let role = s.app.user.role.trim();
    role.is_empty() || role.eq_ignore_ascii_case("owner")
}

// ---------------------------------------------------------------------------
// Tab 1: Discover — Community Gallery
// ---------------------------------------------------------------------------

pub(super) fn render_discover_tab(s: &DesktopState, k: &Kit, t: &PocketTokens) -> El {
    let current_address = s
        .app
        .gallery_index
        .as_ref()
        .map(|g| g.address.as_str())
        .filter(|a| !a.is_empty())
        .unwrap_or("");
    let address_label = if current_address.is_empty() {
        "Community gallery"
    } else {
        current_address
    };

    let mut index_row = row()
        .max_w(360.0)
        .min_w(0.0)
        .gap(6.0)
        .items_center()
        .child(icons::svg(&icons::GLOBE, 13.5, t.muted))
        .child(text("Index:").font(k.ty.small).color(t.faint))
        .child(
            text(address_label)
                .font(k.ty.mono)
                .color(t.muted)
                .truncate()
                .grow(1.0),
        );

    if is_owner_or_local(s) && !s.gallery_ui.index_editing {
        let addr_for_edit = current_address.to_string();
        index_row = index_row.child(secondary_button(
            "gal-index-change",
            "Change",
            k,
            t,
            move |st| {
                st.gallery_ui.open_index_editor(&addr_for_edit);
                if st.gallery_ui.index_default.is_none() {
                    st.send_command(BackendCommand::LoadGallerySettings);
                }
            },
        ));
    }

    let top_bar = row()
        .key("ext-discover-topbar")
        .w_full()
        .px(28.0)
        .py(14.0)
        .gap(14.0)
        .items_center()
        .border_sides([0.0, 0.0, 1.0, 0.0], t.hair)
        .child(
            col()
                .key("ext-discover-search-wrap")
                .grow(1.0)
                .min_w(0.0)
                .child(
                    TextInput::new(&s.ext_search_edit)
                        .placeholder("Search community extensions & themes…")
                        .width(None)
                        .on_edit(|st: &mut DesktopState| &mut st.ext_search_edit)
                        .build(k),
                ),
        )
        .child(index_row);

    let list_body = match s.app.gallery_index.as_ref() {
        None => col()
            .w_full()
            .py(48.0)
            .center()
            .gap(10.0)
            .child(
                text("Gallery index not loaded yet")
                    .font(k.ty.ui_medium)
                    .color(t.muted),
            )
            .child(secondary_button(
                "gal-discover-load",
                "Load gallery",
                k,
                t,
                |st| {
                    st.dispatch(AppAction::LoadGallery { refresh: false });
                },
            )),
        Some(index) => render_discover_cards(s, index, k, t),
    };

    let mut root = col()
        .key("ext-discover-tab")
        .w_full()
        .h(700.0)
        .shrink()
        .min_h(0.0)
        .child(top_bar);

    if s.gallery_ui.index_editing {
        root = root.child(render_index_editor(s, current_address, k, t));
    }

    root.child(
        col()
            .key("ext-discover-scroll")
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .scroll(ScrollSpec::default())
            .child(list_body)
            .pocket_scroll_bar(k),
    )
}

fn render_index_editor(s: &DesktopState, current_address: &str, k: &Kit, t: &PocketTokens) -> El {
    let busy = s.gallery_ui.index_busy;
    let mut actions = row()
        .w_full()
        .min_w(0.0)
        .gap(8.0)
        .items_center()
        .flex_wrap();

    if let Some(default_addr) = s
        .gallery_ui
        .index_default
        .as_deref()
        .filter(|d| !d.is_empty() && *d != current_address)
    {
        let label = format!("Use the default ({default_addr})");
        actions = actions.child(secondary_button_disabled(
            "gal-index-reset",
            &label,
            busy,
            k,
            t,
            |st| {
                if st.gallery_ui.index_busy {
                    return;
                }
                st.gallery_ui.index_busy = true;
                st.gallery_ui.index_error = None;
                st.send_command(BackendCommand::SaveGallerySettings {
                    index: String::new(),
                });
            },
        ));
    }

    actions = actions
        .child(secondary_button_disabled(
            "gal-index-cancel",
            "Cancel",
            busy,
            k,
            t,
            |st| {
                st.gallery_ui.close_index_editor();
            },
        ))
        .child(primary_button_disabled(
            "gal-index-save",
            if busy { "Saving…" } else { "Save" },
            busy,
            k,
            t,
            |st| {
                if st.gallery_ui.index_busy {
                    return;
                }
                let next = st.gallery_ui.index_edit.text.trim().to_string();
                st.gallery_ui.index_busy = true;
                st.gallery_ui.index_error = None;
                st.send_command(BackendCommand::SaveGallerySettings { index: next });
            },
        ));

    let mut form = col()
        .key("gal-index-form")
        .w_full()
        .min_w(0.0)
        .px(28.0)
        .py(16.0)
        .gap(12.0)
        .fill(t.well)
        .border_sides([0.0, 0.0, 1.0, 0.0], t.hair)
        .child(
            text("Index (GitHub owner/name or https URL to index.json)")
                .font(k.ty.small_medium)
                .color(t.text),
        )
        .child(
            col().w_full().min_w(0.0).child(
                TextInput::new(&s.gallery_ui.index_edit)
                    .placeholder("owner/repo or https://…/index.json")
                    .width(None)
                    .on_edit(|st: &mut DesktopState| &mut st.gallery_ui.index_edit)
                    .build(k),
            ),
        );

    if let Some(err) = s
        .gallery_ui
        .index_error
        .as_deref()
        .filter(|e| !e.trim().is_empty())
    {
        form = form.child(
            col()
                .key("gal-index-error")
                .w_full()
                .min_w(0.0)
                .padding(8.0)
                .radius(t.r_row)
                .fill(t.err_soft)
                .border(1.0, t.err.alpha(0.45))
                .child(wrapped_text(err, k.ty.small, t.err)),
        );
    }

    form.child(actions)
}

fn render_discover_cards(
    s: &DesktopState,
    index: &GalleryIndexResponse,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let mut inner = col().w_full().px(28.0).py(24.0).gap(16.0);

    if let Some(err) = index.error.as_deref().filter(|e| !e.trim().is_empty()) {
        inner = inner.child(
            col()
                .w_full()
                .padding(10.0)
                .gap(4.0)
                .radius(t.r_card)
                .fill(t.err_soft)
                .border(1.0, t.err.alpha(0.45))
                .child(text("Gallery error").font(k.ty.small_medium).color(t.err))
                .child(wrapped_text(err, k.ty.small, t.err)),
        );
    }

    let needle = s.ext_search_edit.text.trim().to_ascii_lowercase();
    let entries: Vec<&GalleryEntry> = index
        .entries
        .iter()
        .filter(|e| {
            if needle.is_empty() {
                return true;
            }
            e.name.to_ascii_lowercase().contains(&needle)
                || e.title.to_ascii_lowercase().contains(&needle)
                || e.description.to_ascii_lowercase().contains(&needle)
                || e.kind.to_ascii_lowercase().contains(&needle)
                || e.tags
                    .iter()
                    .any(|tag| tag.to_ascii_lowercase().contains(&needle))
        })
        .collect();

    if entries.is_empty() {
        inner = inner.child(
            col().w_full().py(36.0).center().child(
                text(if index.entries.is_empty() {
                    "No gallery entries found."
                } else {
                    "No gallery entries match your search."
                })
                .font(k.ty.small)
                .color(t.muted),
            ),
        );
        return inner;
    }

    for entry in entries {
        let is_installed = entry.installed.is_some()
            || index
                .installed
                .iter()
                .any(|item| item.name == entry.name && item.kind == entry.kind);
        inner = inner.child(render_gallery_entry_card(s, entry, is_installed, k, t));
    }

    inner
}

fn render_gallery_entry_card(
    s: &DesktopState,
    entry: &GalleryEntry,
    is_installed: bool,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let display_title = if entry.title.trim().is_empty() {
        entry.name.as_str()
    } else {
        entry.title.as_str()
    };
    let is_theme = entry.kind.eq_ignore_ascii_case("theme");

    let mut meta_badges = row().gap(5.0).items_center().flex_wrap().child(badge_pill(
        if is_theme { "theme" } else { "extension" },
        if is_theme { t.spark } else { t.link },
        t.well,
        k,
        t,
    ));
    if !entry.version.trim().is_empty() {
        meta_badges = meta_badges.child(badge_pill(
            &format!("v{}", entry.version),
            t.muted,
            t.well,
            k,
            t,
        ));
    }
    for tag in entry.tags.iter().take(6) {
        meta_badges = meta_badges.child(badge_pill(tag, t.faint, t.well, k, t));
    }

    let name_src = entry.name.clone();
    let view_source_btn = secondary_icon_button(
        format!("gal-view-source-{}-{}", entry.kind, entry.name),
        &icons::EYE,
        13.0,
        "View source",
        k,
        t,
        move |st| {
            st.gallery_ui.open_source(name_src.clone());
            st.send_command(BackendCommand::LoadGallerySource {
                name: name_src.clone(),
            });
        },
    );

    // Action buttons
    let actions = if is_installed {
        let name_un = entry.name.clone();
        let mut btn_row = row()
            .gap(6.0)
            .items_center()
            .flex_wrap()
            .child(badge_pill_icon(
                &icons::CHECK,
                12.5,
                "Installed",
                t.ok,
                t.ok_soft,
                k,
                t,
            ));

        if is_theme {
            let (usable, in_use) = gallery_theme_look_state(s, &entry.name);
            let name_look = entry.name.clone();
            btn_row = btn_row
                .child(primary_button_disabled(
                    format!("gal-use-look-{}", entry.name),
                    if in_use { "In use" } else { "Use this look" },
                    !usable || in_use,
                    k,
                    t,
                    move |st| {
                        apply_gallery_theme_look(st, &name_look);
                    },
                ))
                .child(secondary_button(
                    format!("gal-open-appearance-{}", entry.name),
                    "Open Appearance",
                    k,
                    t,
                    |st| {
                        st.gallery_ui.close_subview();
                        st.app.active_modal = Some(ActiveModal::Appearance);
                    },
                ));
        } else {
            let review_this = s.gallery_ui.review_busy.as_deref() == Some(entry.name.as_str());
            let review_any = s.gallery_ui.review_busy.is_some();
            let name_rev = entry.name.clone();
            btn_row = btn_row.child(secondary_icon_button_disabled(
                format!("gal-review-{}", entry.name),
                &icons::SPARKLE,
                13.0,
                if review_this {
                    "Starting review…"
                } else {
                    "Ask Pi to review"
                },
                review_any,
                k,
                t,
                move |st| {
                    request_gallery_review(st, name_rev.clone());
                },
            ));
        }

        btn_row.child(view_source_btn).child(danger_icon_button(
            format!("gal-uninstall-{}-{}", entry.kind, entry.name),
            &icons::TRASH,
            13.0,
            "Uninstall",
            k,
            t,
            move |st: &mut DesktopState| {
                if is_theme && st.active_look_id() == name_un {
                    st.choose_look(ThemeLook::Pocket);
                }
                st.dispatch(AppAction::GalleryUninstall(name_un.clone()));
            },
        ))
    } else {
        let name_off = entry.name.clone();
        let pin_off = entry.pin.clone();
        let mut btn_row = row()
            .gap(6.0)
            .items_center()
            .flex_wrap()
            .child(secondary_button(
                format!("gal-install-off-{}-{}", entry.kind, entry.name),
                if is_theme {
                    "Install theme"
                } else {
                    "Install turned off"
                },
                k,
                t,
                move |st| {
                    st.dispatch(AppAction::GalleryInstall {
                        name: name_off.clone(),
                        pin: pin_off.clone(),
                        enable_file: None,
                    });
                },
            ));
        if !is_theme {
            let name_on = entry.name.clone();
            let pin_on = entry.pin.clone();
            let enable_file = format!("{}.ts", entry.name);
            btn_row = btn_row.child(primary_icon_button(
                format!("gal-install-on-{}-{}", entry.kind, entry.name),
                &icons::PLUS,
                13.5,
                "Install & turn on",
                k,
                t,
                move |st| {
                    st.dispatch(AppAction::GalleryInstall {
                        name: name_on.clone(),
                        pin: pin_on.clone(),
                        enable_file: Some(enable_file.clone()),
                    });
                },
            ));
        }
        btn_row.child(view_source_btn)
    };

    let mut card = col()
        .key(format!("gal-entry-{}-{}", entry.kind, entry.name))
        .w_full()
        .min_w(0.0)
        .padding(18.0)
        .gap(12.0)
        .radius(t.r_card)
        .fill(t.card)
        .border(1.0, t.hair_strong)
        .child(
            col()
                .w_full()
                .min_w(0.0)
                .gap(4.0)
                .child(
                    row()
                        .w_full()
                        .min_w(0.0)
                        .gap(8.0)
                        .items_center()
                        .child(
                            text(display_title)
                                .font(k.ty.ui_medium)
                                .color(t.text)
                                .truncate(),
                        )
                        .child(text(&entry.name).font(k.ty.mono).color(t.faint).truncate()),
                )
                .child(meta_badges),
        );

    if !entry.description.trim().is_empty() {
        card = card.child(wrapped_text(&entry.description, k.ty.ui, t.body));
    }

    if let Some(reach_el) =
        render_reach_badges(s.app.gallery_reach.get(&entry.name), is_theme, k, t)
    {
        card = card.child(reach_el);
    }

    card.child(actions)
}

fn render_reach_badges(
    reach: Option<&Value>,
    is_theme: bool,
    k: &Kit,
    t: &PocketTokens,
) -> Option<El> {
    let reach = reach?;

    if let Some(err) = reach.get("error").and_then(Value::as_str) {
        return Some(row().w_full().gap(6.0).items_center().child(badge_pill(
            &format!("Reach scan: {err}"),
            t.warn,
            t.warn_soft,
            k,
            t,
        )));
    }

    if is_theme && reach.get("palette").is_some() {
        return Some(row().w_full().gap(6.0).items_center().child(badge_pill(
            "Static theme palette",
            t.ok,
            t.ok_soft,
            k,
            t,
        )));
    }

    let scanned = reach.get("scanned").unwrap_or(reach);
    let network = string_vec(scanned.get("network"));
    let keys = string_vec(scanned.get("keys"));
    let programs = string_vec(scanned.get("programs"));
    let files = string_vec(scanned.get("files"));

    let mut badges = row().w_full().gap(6.0).flex_wrap().items_center();
    if network.is_empty() && keys.is_empty() && programs.is_empty() && files.is_empty() {
        badges = badges.child(badge_pill_icon(
            &icons::SHIELD,
            12.0,
            "No external reach detected",
            t.ok,
            t.ok_soft,
            k,
            t,
        ));
    } else {
        if !network.is_empty() {
            badges = badges.child(badge_pill(
                &format_reach_badge("Network", &network),
                t.link,
                t.well,
                k,
                t,
            ));
        }
        if !keys.is_empty() {
            badges = badges.child(badge_pill(
                &format_reach_badge("Keys", &keys),
                t.warn,
                t.warn_soft,
                k,
                t,
            ));
        }
        if !programs.is_empty() {
            badges = badges.child(badge_pill(
                &format_reach_badge("Programs", &programs),
                t.warn,
                t.warn_soft,
                k,
                t,
            ));
        }
        if !files.is_empty() {
            badges = badges.child(badge_pill(
                &format_reach_badge("Files", &files),
                t.muted,
                t.well,
                k,
                t,
            ));
        }
    }

    Some(badges)
}

fn string_vec(v: Option<&Value>) -> Vec<String> {
    v.and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(|x| x.as_str().map(ToOwned::to_owned))
                .collect()
        })
        .unwrap_or_default()
}

fn format_reach_badge(label: &str, items: &[String]) -> String {
    let preview: Vec<&str> = items.iter().take(2).map(String::as_str).collect();
    if items.len() <= 2 {
        format!("{label} ({}): {}", items.len(), preview.join(", "))
    } else {
        format!(
            "{label} ({}): {}, +{}",
            items.len(),
            preview.join(", "),
            items.len() - 2
        )
    }
}
