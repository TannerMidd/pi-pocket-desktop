//! The "Pi Pocket Desktop" section of the Updates screen: this app's own version, a newer
//! release, and its 1-click update (UPD).

use rune::{Cursor, El, Icon, Tx, col, el, row, text};
use rune_kit::{FocusRingMetrics, Kit, headless};

use crate::app_state::DesktopState;
use crate::text_flow::TextFlow;
use crate::theme_kit::PocketTokens;
use crate::ui::icons;
use crate::ui::overlays::checkbox_box;
use crate::ui::sheets_settings::widgets::sheet_toggle;
use crate::updater::{AppUpdateState, CURRENT_VERSION, RELEASES_PAGE_URL};

fn focus_ring(el: El, k: &Kit) -> El {
    let fr = k
        .metrics
        .focus_ring
        .unwrap_or_else(|| FocusRingMetrics::kit(k));
    k.focus_ring(el, fr.width, fr.offset)
}

/// A keyboard button with a name. `primary` draws the brand look.
fn button(
    key: &str,
    icon: Option<&'static Icon>,
    label: &str,
    primary: bool,
    k: &Kit,
    t: &PocketTokens,
    on_press: impl Fn(&mut DesktopState, &mut Tx) + 'static,
) -> El {
    let (fill, hover, ink) = if primary {
        (t.brand_fill, t.brand_fill_hover, t.brand_fill_ink)
    } else {
        (t.card, t.card_raised, t.text)
    };
    let mut content = row()
        .key(key)
        .px(11.0)
        .py(6.0)
        .gap(5.5)
        .items_center()
        .radius(t.r_control)
        .fill(fill)
        .hover_fill(hover)
        .fluid();
    if !primary {
        content = content.border(1.0, t.hair_strong);
    }
    if let Some(icon) = icon {
        content = content.child(icons::svg(icon, 13.0, if primary { ink } else { t.muted }));
    }
    let content = content.child(text(label).font(k.ty.small_medium).color(ink).truncate());
    headless::Button::new(focus_ring(content.cursor(Cursor::Pointer).hit(), k))
        .label(label)
        .press_on_return(true)
        .on_press(on_press)
        .build()
}

fn open_url(st: &mut DesktopState, tx: &mut Tx, url: &str) {
    let Some(url) = crate::links::safe_web_url(url) else {
        st.app.push_notice("error", "The release page address is not valid.");
        return;
    };
    if let Err(err) = tx.open_url(url.as_str()) {
        st.app
            .push_notice("error", format!("Could not open the browser: {err}"));
    }
}

fn line(words: impl Into<String>, color: rune::Color, k: &Kit) -> El {
    col()
        .w_full()
        .min_w(0.0)
        .child(text(words.into()).font(k.ty.small).color(color).flow())
}

/// What the section says on its first line.
pub(crate) fn status_words(u: &AppUpdateState) -> String {
    if u.restarting {
        "Restarting into the new version…".to_string()
    } else if u.installing {
        "Installing…".to_string()
    } else if let Some((done, total)) = u.progress {
        match total {
            Some(total) if total > 0 => format!(
                "Downloading… {} of {} MB",
                done / (1024 * 1024),
                total.div_ceil(1024 * 1024)
            ),
            _ => format!("Downloading… {} MB", done / (1024 * 1024)),
        }
    } else if let Some(latest) = &u.latest {
        format!("{} is available", latest.version)
    } else if u.checking {
        "Checking…".to_string()
    } else if u.check_error.is_some() {
        "Could not check for updates".to_string()
    } else if u.checked {
        "Up to date".to_string()
    } else if !u.check_enabled {
        "Automatic checks are off".to_string()
    } else {
        "Not checked yet".to_string()
    }
}

/// The section, above the server's.
pub(crate) fn app_update_section(s: &DesktopState, k: &Kit, t: &PocketTokens) -> El {
    let u = &*s.app_update;
    let mut card = col()
        .key("app-update")
        .w_full()
        .min_w(0.0)
        .padding(12.0)
        .gap(8.0)
        .radius(t.r_card)
        .fill(t.card)
        .border(1.0, t.hair);

    let status_color = if u.latest.is_some() && !u.busy() {
        t.brand
    } else {
        t.muted
    };
    card = card.child(
        row()
            .key("app-update-head")
            .w_full()
            .min_w(0.0)
            .gap(8.0)
            .items_center()
            .child(
                col().grow(1.0).fluid().child(
                    text(format!("Pi Pocket Desktop v{CURRENT_VERSION}"))
                        .font(k.ty.ui_medium)
                        .color(t.text)
                        .truncate(),
                ),
            )
            .child(
                el().key("app-update-status").fluid().child(
                    text(status_words(u))
                        .font(k.ty.small_medium)
                        .color(status_color)
                        .truncate(),
                ),
            ),
    );

    if let Some(result) = u.last_result.as_ref().filter(|r| !r.ok) {
        let mut words = result.message.clone();
        if let Some(log) = &result.log {
            words.push_str(&format!(" The log is in {}.", log.display()));
        }
        card = card.child(line(words, t.err, k).key("app-update-last-result"));
    }

    if let Some((done, total)) = u.progress {
        let frac = total
            .filter(|t| *t > 0)
            .map_or(0.0, |t| (done as f32 / t as f32).clamp(0.0, 1.0));
        card = card.child(
            row()
                .key("app-update-progress")
                .w_full()
                .h(6.0)
                .radius(3.0)
                .fill(t.well)
                .child(el().w_frac(frac).h_full().radius(3.0).fill(t.brand)),
        );
    }

    if let Some(err) = &u.apply_error {
        card = card.child(line(err.clone(), t.err, k).key("app-update-error"));
    } else if let Some(err) = &u.check_error {
        card = card.child(line(err.clone(), t.muted, k).key("app-update-check-error"));
    }

    if let Some(steps) = &u.manual {
        card = card.child(line(steps.reason.clone(), t.text, k).key("app-update-manual-reason"));
        if let Some(command) = &steps.command {
            let copy = command.clone();
            card = card.child(
                row()
                    .key("app-update-manual-command")
                    .w_full()
                    .min_w(0.0)
                    .gap(8.0)
                    .items_center()
                    .padding(8.0)
                    .radius(t.r_control)
                    .fill(t.well)
                    .child(
                        col().grow(1.0).fluid().child(
                            text(command.clone())
                                .font(k.ty.mono)
                                .color(t.text)
                                .flow(),
                        ),
                    )
                    .child(button(
                        "app-update-copy",
                        Some(&icons::COPY),
                        "Copy",
                        false,
                        k,
                        t,
                        move |st, tx| {
                            tx.copy(copy.clone());
                            st.app.push_notice("info", "Command copied");
                        },
                    )),
            );
        }
    }

    let mut actions = row()
        .key("app-update-actions")
        .w_full()
        .min_w(0.0)
        .gap(8.0)
        .items_center()
        .wrap();
    if u.confirm_busy {
        card = card.child(
            line(
                "Sessions are working: update anyway? The app restarts, and its server stops the work.",
                t.warn,
                k,
            )
            .key("app-update-confirm"),
        );
        actions = actions
            .child(button(
                "app-update-confirm-yes",
                Some(&icons::RELOAD),
                "Update anyway",
                true,
                k,
                t,
                |st, _| st.start_app_update(true),
            ))
            .child(button(
                "app-update-confirm-no",
                None,
                "Cancel",
                false,
                k,
                t,
                |st, _| st.app_update.confirm_busy = false,
            ));
    } else if let Some(latest) = u.latest.as_ref().filter(|_| !u.busy()) {
        if let Some(steps) = &u.manual {
            let url = steps.url.clone();
            actions = actions.child(button(
                "app-update-open-page",
                Some(&icons::EXTERNAL),
                "Open download page",
                true,
                k,
                t,
                move |st, tx| open_url(st, tx, &url),
            ));
        } else {
            let label = if u.apply_error.is_some() {
                "Try again"
            } else {
                "Update and restart"
            };
            actions = actions.child(button(
                "app-update-apply",
                Some(&icons::RELOAD),
                label,
                true,
                k,
                t,
                |st, _| st.start_app_update(false),
            ));
        }
        let notes = latest.notes_url.clone();
        actions = actions.child(button(
            "app-update-notes",
            Some(&icons::EXTERNAL),
            "Release notes",
            false,
            k,
            t,
            move |st, tx| open_url(st, tx, &notes),
        ));
    } else if !u.busy() {
        let label = if u.checking { "Checking…" } else { "Check now" };
        actions = actions
            .child(button(
                "app-update-check",
                Some(&icons::RELOAD),
                label,
                false,
                k,
                t,
                |st, _| st.check_app_update_now(),
            ))
            .child(button(
                "app-update-releases",
                Some(&icons::EXTERNAL),
                "All releases",
                false,
                k,
                t,
                |st, tx| open_url(st, tx, RELEASES_PAGE_URL),
            ));
    }
    card = card.child(actions);

    let enabled = u.check_enabled;
    card = card.child(sheet_toggle(
        row()
            .key("app-update-auto")
            .w_full()
            .min_w(0.0)
            .gap(8.0)
            .items_center()
            .child(checkbox_box(enabled, k, t))
            .child(
                col().grow(1.0).fluid().child(
                    text("Check GitHub for a new version at start and every 6 hours")
                        .font(k.ty.small)
                        .color(t.text)
                        .flow(),
                ),
            ),
        "Check for new versions automatically",
        None,
        enabled,
        k,
        move |st| st.set_check_app_updates(!enabled),
    ));
    card
}
