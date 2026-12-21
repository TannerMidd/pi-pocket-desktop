use pp_protocol::types::{ACCESS_MODES, PersonSummary, access_mode_description, access_mode_label};
use rune::{Color, Cursor, El, SurfaceFit, Tx, col, el, row, text};
use rune_kit::{Kit, headless};
use serde_json::{Value, json};

use crate::app_state::{DesktopState, Overlay};
use crate::theme_kit::PocketTokens;
use crate::ui::account::render_avatar_circle;
use crate::ui::icons;
use crate::ui::sheets_settings::widgets::{kit_focus_ring, sheet_button, sheet_toggle};
use crate::worker::BackendCommand;

use crate::ui::overlays::{
    badge_pill, checkbox_box, push_modal,
    secondary_button,
};

use super::widgets::{empty_state_box, parity_modal_header, parity_modal_header_with_actions, icon_primary_button, icon_secondary_button, icon_danger_button, pill_choice};
use super::close_parity_overlay;

// ===========================================================================
// 6. Overlay::Invite & Overlay::People
// ===========================================================================

fn format_invite_code(code: &str) -> String {
    let clean: String = code.chars().filter(|c| !c.is_whitespace()).collect();
    if clean.len() == 10 {
        format!("{} {}", &clean[..5], &clean[5..])
    } else {
        clean
    }
}

pub(crate) fn render_access_mode_panel(
    key_prefix: &str,
    regenerate_invite_on_switch: bool,
    s: &DesktopState,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let active_mode = s.effective_access_mode();
    let switching = s.access_switching;
    let is_local_only = active_mode == "local";
    let in_connect = key_prefix == "connect-access";

    let status_pill = if switching {
        badge_pill("Switching…", t.warn, t.warn_soft, k, t)
    } else if is_local_only {
        badge_pill(access_mode_label(active_mode), t.muted, t.well, k, t)
    } else {
        badge_pill(access_mode_label(active_mode), t.ok, t.ok_soft, k, t)
    };

    let mut mode_pills = row()
        .key(format!("{key_prefix}-pills"))
        .w_full()
        .gap(6.0)
        .flex_wrap()
        .items_center();

    for &(mode_id, short_label, _desc) in ACCESS_MODES {
        let is_selected = active_mode == mode_id;
        let id_owned = mode_id.to_string();
        mode_pills = mode_pills.child(
            pill_choice(
                &format!("{key_prefix}-mode-{mode_id}"),
                short_label,
                is_selected,
                k,
                t,
                move |st: &mut DesktopState| {
                    if st.access_switching {
                        return;
                    }
                    if st.effective_access_mode() == id_owned && st.access_switch_error.is_none() {
                        return;
                    }
                    if in_connect {
                        st.request_access_mode_switch_in_connect(id_owned.clone());
                        return;
                    }
                    let regen = regenerate_invite_on_switch && st.app.active_invite.is_some();
                    st.request_access_mode_switch(id_owned.clone(), regen);
                },
            )
            .min_h(38.0)
            .items_center(),
        );
    }

    let mut panel = col()
        .key(format!("{key_prefix}-panel"))
        .w_full()
        .padding(16.0)
        .gap(12.0)
        .radius(t.r_card)
        .fill(t.card)
        .border(1.0, t.hair)
        .child(
            row()
                .w_full()
                .gap(8.0)
                .items_center()
                .justify_between()
                .child(
                    row()
                        .gap(6.0)
                        .items_center()
                        .child(icons::svg(&icons::SMARTPHONE, 14.0, t.brand))
                        .child(
                            text("Phone & Remote Access")
                                .font(k.ty.body_medium)
                                .color(t.text),
                        ),
                )
                .child(status_pill),
        )
        .child(mode_pills)
        .child(
            text(access_mode_description(active_mode))
                .font(k.ty.ui)
                .color(t.muted)
                .wrap(),
        );

    if let Some(access_url) = s.effective_access_url() {
        let url_copy = access_url.to_string();
        panel = panel.child(
            row()
                .key(format!("{key_prefix}-url-row"))
                .w_full()
                .px(8.0)
                .py(5.0)
                .gap(8.0)
                .items_center()
                .radius(t.r_row)
                .fill(t.well)
                .border(1.0, t.hair)
                .child(el().size(6.0, 6.0).radius(t.r_pill).fill(t.ok))
                .child(
                    col()
                        .grow(1.0)
                        .min_w(0.0)
                        .child(text(access_url).font(k.ty.mono).color(t.text).truncate()),
                )
                .child({
                    let copy_body = kit_focus_ring(
                        row()
                            .key(format!("{key_prefix}-copy-url"))
                            .min_w(24.0)
                            .min_h(38.0)
                            .px(12.0)
                            .py(6.0)
                            .gap(6.0)
                            .items_center()
                            .justify_center()
                            .radius(t.r_control)
                            .fill(t.card)
                            .border(1.0, t.hair)
                            .hover_fill(k.c.hover)
                            .help("Copy server access URL")
                            .cursor(Cursor::Pointer)
                            .hit()
                            .child(icons::svg(&icons::COPY, 12.0, t.muted).a11y_hidden())
                            .child(text("Copy").font(k.ty.ui_medium).color(t.text)),
                        k,
                    );
                    headless::Button::new(copy_body)
                        .label("Copy server access URL")
                        .press_on_return(true)
                        .on_press(move |st: &mut DesktopState, tx: &mut Tx| {
                            tx.copy(url_copy.clone());
                            st.app.push_notice("info", "Copied server access URL");
                        })
                        .build()
                }),
        );
    }

    if let Some((err_msg, ext_cmd)) = s.access_switch_error.as_ref() {
        let mut err_box = col()
            .key(format!("{key_prefix}-error"))
            .w_full()
            .padding(9.0)
            .gap(6.0)
            .radius(t.r_row)
            .fill(t.warn_soft)
            .border(1.0, t.warn.alpha(0.45))
            .child(
                row()
                    .w_full()
                    .gap(6.0)
                    .items_start()
                    .child(icons::svg(&icons::ALERT, 13.5, t.warn))
                    .child(
                        col()
                            .grow(1.0)
                            .min_w(0.0)
                            .child(text(err_msg).font(k.ty.small).color(t.text).wrap()),
                    ),
            );

        if let Some(cmd) = ext_cmd.as_ref() {
            let cmd_copy = cmd.clone();
            err_box = err_box.child(
                row()
                    .w_full()
                    .px(8.0)
                    .py(5.0)
                    .gap(8.0)
                    .items_center()
                    .radius(t.r_row)
                    .fill(t.well)
                    .border(1.0, t.hair)
                    .child(
                        col()
                            .grow(1.0)
                            .min_w(0.0)
                            .child(text(cmd).font(k.ty.mono).color(t.text).truncate()),
                    )
                    .child({
                        let copy_cmd_body = kit_focus_ring(
                            row()
                                .key(format!("{key_prefix}-copy-cmd"))
                                .min_w(24.0)
                                .min_h(38.0)
                                .px(12.0)
                                .py(6.0)
                                .gap(6.0)
                                .items_center()
                                .justify_center()
                                .radius(t.r_control)
                                .fill(t.card)
                                .border(1.0, t.hair_strong)
                                .hover_fill(k.c.hover)
                                .help("Copy CLI command")
                                .cursor(Cursor::Pointer)
                                .hit()
                                .child(icons::svg(&icons::COPY, 12.0, t.muted).a11y_hidden())
                                .child(text("Copy cmd").font(k.ty.ui_medium).color(t.text)),
                            k,
                        );
                        headless::Button::new(copy_cmd_body)
                            .label("Copy cmd")
                            .press_on_return(true)
                            .on_press(move |st: &mut DesktopState, tx: &mut Tx| {
                                tx.copy(cmd_copy.clone());
                                st.app.push_notice("info", "Copied CLI command");
                            })
                            .build()
                    }),
            );
        }

        panel = panel.child(err_box);
    }

    panel
}

fn invite_switch_button(
    key: &'static str,
    label: &'static str,
    primary: bool,
    disabled: bool,
    k: &Kit,
    t: &PocketTokens,
    on_press: impl Fn(&mut DesktopState) + 'static,
) -> El {
    let mut body = if primary {
        row()
            .key(key)
            .min_h(38.0)
            .px(14.0)
            .py(6.0)
            .gap(5.5)
            .items_center()
            .radius(t.r_control)
            .fill(t.brand_fill)
            .child(icons::svg(&icons::GLOBE, 13.0, t.brand_fill_ink).a11y_hidden())
            .child(text(label).font(k.ty.ui_medium).color(t.brand_fill_ink))
    } else {
        row()
            .key(key)
            .min_h(38.0)
            .px(14.0)
            .py(5.5)
            .gap(5.5)
            .items_center()
            .radius(t.r_control)
            .fill(t.card)
            .border(1.0, t.hair_strong)
            .child(icons::svg(&icons::GLOBE, 13.0, t.muted).a11y_hidden())
            .child(text(label).font(k.ty.small_medium).color(t.text))
    };
    if !disabled {
        body = body.hover_fill(if primary {
            t.brand_fill_hover
        } else {
            t.card_raised
        });
    }
    let btn = sheet_button(body, label, disabled, k, on_press);
    if disabled {
        btn.description("A switch is running")
            .help("A switch is running")
    } else {
        btn
    }
}

pub(super) fn push_invite(overlays: &mut Vec<El>, s: &DesktopState, k: &Kit, t: &PocketTokens) {
    let is_owner = s.app.user.role.eq_ignore_ascii_case("owner");
    let collab = s.is_collab_mode();
    let as_owner = s.invite_as_owner && is_owner;
    let title = if as_owner {
        "Sign in your other device"
    } else if collab {
        "Invite someone"
    } else {
        "Sign in another device"
    };
    let header = parity_modal_header(
        &icons::QR_CODE,
        t.brand,
        title,
        Some("Scan a QR code, share a one-time join code, or switch phone access mode."),
        k,
    );

    let role_is_viewer = s.invite_role.eq_ignore_ascii_case("viewer");
    let scope_session = s.invite_scope_session;
    let active_cid = s.app.active_session;
    let minutes = s.invite_minutes;

    let mut body = super::sections();

    // Active invite display with crisp native QR code (shown first when active so QR & local-only
    // warnings are immediately visible without scrolling past options).
    if let Some(inv) = s.app.active_invite.as_ref() {
        let code_formatted = format_invite_code(&inv.code);
        let code_copy = inv.code.clone();
        let url_copy = inv.url.clone();
        let code_cancel = inv.code.clone();
        let qr_pixels = s
            .invite_qr_pixels
            .as_ref()
            .filter(|(c, _)| c == &inv.code)
            .map(|(_, px)| px.clone())
            .or_else(|| inv.svg.as_deref().and_then(crate::qr::qr_svg_to_pixels));

        let mut detail_col = col()
            .grow(1.0)
            .min_w(0.0)
            .gap(8.0)
            .child(
                row()
                    .w_full()
                    .gap(6.0)
                    .items_center()
                    .justify_between()
                    .child(text("ACTIVE INVITE CODE").font(k.ty.small_medium).color(t.brand))
                    .child(badge_pill(
                        &format!("{} · {}m", inv.grant.role, inv.minutes),
                        t.text,
                        t.well,
                        k,
                        t,
                    )),
            )
            .child(
                row()
                    .w_full()
                    .padding(10.0)
                    .gap(8.0)
                    .items_center()
                    .justify_between()
                    .radius(t.r_row)
                    .fill(t.well)
                    .border(1.0, t.hair)
                    .child(
                        text(code_formatted)
                            .font(rune::TextStyle {
                                size: 22.0,
                                ..k.ty.mono
                            })
                            .color(t.text),
                    ),
            )
            .child(
                row()
                    .w_full()
                    .gap(8.0)
                    .flex_wrap()
                    .items_center()
                    .child({
                        let copy_code_body = kit_focus_ring(
                            row()
                                .key("invite-copy-code")
                                .min_w(24.0)
                                .min_h(38.0)
                                .px(12.0)
                                .py(6.0)
                                .gap(6.0)
                                .items_center()
                                .justify_center()
                                .radius(t.r_control)
                                .fill(t.brand_fill)
                                .hover_fill(t.brand_fill_hover)
                                .cursor(Cursor::Pointer)
                                .hit()
                                .child(
                                    icons::svg(&icons::COPY, 12.5, t.brand_fill_ink).a11y_hidden(),
                                )
                                .child(
                                    text("Copy code")
                                        .font(k.ty.ui_medium)
                                        .color(t.brand_fill_ink),
                                ),
                            k,
                        );
                        headless::Button::new(copy_code_body)
                            .label("Copy code")
                            .press_on_return(true)
                            .on_press(move |st: &mut DesktopState, tx: &mut Tx| {
                                tx.copy(code_copy.clone());
                                st.app.push_notice("info", "Copied invite code");
                            })
                            .build()
                    })
                    .child({
                        let copy_url_body = kit_focus_ring(
                            row()
                                .key("invite-copy-url")
                                .min_w(24.0)
                                .min_h(38.0)
                                .px(12.0)
                                .py(6.0)
                                .gap(6.0)
                                .items_center()
                                .justify_center()
                                .radius(t.r_control)
                                .fill(t.well)
                                .border(1.0, t.hair_strong)
                                .hover_fill(k.c.hover)
                                .cursor(Cursor::Pointer)
                                .hit()
                                .child(icons::svg(&icons::COPY, 12.5, t.muted).a11y_hidden())
                                .child(text("Copy link").font(k.ty.ui_medium).color(t.text)),
                            k,
                        );
                        headless::Button::new(copy_url_body)
                            .label("Copy link")
                            .press_on_return(true)
                            .on_press(move |st: &mut DesktopState, tx: &mut Tx| {
                                tx.copy(url_copy.clone());
                                st.app.push_notice("info", "Copied invite link");
                            })
                            .build()
                    }),
            )
            .child(
                col()
                    .w_full()
                    .min_w(0.0)
                    .px(10.0)
                    .py(8.0)
                    .radius(t.r_row)
                    .fill(t.well)
                    .border(1.0, t.hair)
                    .child(text(&inv.url).font(k.ty.mono).color(t.body).wrap()),
            );

        if qr_pixels.is_some() {
            detail_col = detail_col.child(
                text("Scan the QR code with your phone camera to sign in instantly.")
                    .font(k.ty.small)
                    .color(t.muted)
                    .wrap(),
            );
        }

        let mut top_section = row().w_full().gap(14.0).items_start();
        if let Some(px) = qr_pixels {
            top_section = top_section.child(
                col()
                    .key("invite-qr-card")
                    .padding(10.0)
                    .radius(t.r_card)
                    .fill(Color::srgb_u8(255, 255, 255))
                    .border(1.0, t.hair_strong)
                    .center()
                    .child(
                        el().key("invite-qr-image")
                            .label("QR code for the invite link")
                            .size(196.0, 196.0)
                            .pixels_fit(&px, SurfaceFit::Fit),
                    ),
            );
        }
        top_section = top_section.child(detail_col);

        let mut inv_card = col()
            .key("active-invite-card")
            .w_full()
            .padding(18.0)
            .gap(12.0)
            .radius(t.r_card)
            .fill(t.card)
            .border(1.0, t.brand.alpha(0.45))
            .child(top_section);

        if inv.local {
            let switching = s.access_switching;
            inv_card = inv_card.child(
                col()
                    .key("invite-local-warning")
                    .w_full()
                    .padding(12.0)
                    .gap(10.0)
                    .radius(t.r_row)
                    .fill(t.warn_soft)
                    .border(1.0, t.warn.alpha(0.5))
                    .child(
                        row()
                            .w_full()
                            .gap(8.0)
                            .items_start()
                            .child(icons::svg(&icons::ALERT, 14.0, t.warn).a11y_hidden())
                            .child(
                                col()
                                    .grow(1.0)
                                    .min_w(0.0)
                                    .child(
                                        text("Local-only mode (127.0.0.1) — phones can't reach this link yet. Switch access to LAN, Cloudflare Tunnel, or Tailscale below to connect from your phone.")
                                            .font(k.ty.small)
                                            .color(t.text)
                                            .wrap(),
                                    ),
                            ),
                    )
                    .child(
                        row()
                            .w_full()
                            .gap(10.0)
                            .flex_wrap()
                            .items_center()
                            .child(invite_switch_button(
                                "invite-switch-lan",
                                "Switch to LAN",
                                false,
                                switching,
                                k,
                                t,
                                |st| {
                                    if st.access_switching {
                                        return;
                                    }
                                    st.request_access_mode_switch("lan", true);
                                },
                            ))
                            .child(invite_switch_button(
                                "invite-switch-cloudflare",
                                "Switch to Cloudflare",
                                true,
                                switching,
                                k,
                                t,
                                |st| {
                                    if st.access_switching {
                                        return;
                                    }
                                    st.request_access_mode_switch("cloudflare", true);
                                },
                            )),
                    ),
            );
        }

        if !inv.alternatives.is_empty() {
            let mut alts = col().w_full().gap(6.0).child(
                text("LAN ALTERNATIVES")
                    .font(k.ty.small_medium)
                    .color(t.muted),
            );
            for (idx, alt) in inv.alternatives.iter().enumerate() {
                let alt_copy = alt.clone();
                alts = alts.child(
                    row()
                        .key(format!("invite-alt-{idx}"))
                        .w_full()
                        .gap(8.0)
                        .items_center()
                        .child(
                            col()
                                .grow(1.0)
                                .min_w(0.0)
                                .child(text(alt).font(k.ty.mono).color(t.muted).truncate()),
                        )
                        .child({
                            let alt_label = format!("Copy {alt}");
                            let copy_alt_body = kit_focus_ring(
                                row()
                                    .key(format!("invite-alt-copy-{idx}"))
                                    .min_w(24.0)
                                    .min_h(38.0)
                                    .px(12.0)
                                    .py(6.0)
                                    .gap(6.0)
                                    .items_center()
                                    .justify_center()
                                    .radius(t.r_control)
                                    .fill(t.well)
                                    .border(1.0, t.hair)
                                    .hover_fill(k.c.hover)
                                    .help(alt_label.clone())
                                    .cursor(Cursor::Pointer)
                                    .hit()
                                    .child(icons::svg(&icons::COPY, 12.0, t.muted).a11y_hidden())
                                    .child(text("Copy").font(k.ty.ui_medium).color(t.text)),
                                k,
                            );
                            headless::Button::new(copy_alt_body)
                                .label(alt_label)
                                .press_on_return(true)
                                .on_press(move |st: &mut DesktopState, tx: &mut Tx| {
                                    tx.copy(alt_copy.clone());
                                    st.app.push_notice("info", "Copied LAN invite link");
                                })
                                .build()
                        }),
                );
            }
            inv_card = inv_card.child(alts);
        }

        inv_card = inv_card.child(row().w_full().justify_end().child(icon_danger_button(
            "invite-cancel",
            &icons::TRASH,
            "Cancel invite",
            k,
            t,
            move |st| {
                st.app.active_invite = None;
                st.invite_qr_pixels = None;
                st.send_command(BackendCommand::CancelInvite {
                    code: code_cancel.clone(),
                });
            },
        )));

        body = body.child(inv_card);
    }

    // Phone / Remote Access mode switcher
    body = body.child(render_access_mode_panel("invite-access", true, s, k, t));

    // Owner checkbox + warning (owners only, matching web/sheets/people.js)
    if is_owner {
        let owner_toggle = sheet_toggle(
            row()
                .key("invite-owner-toggle")
                .w_full()
                .min_h(44.0)
                .px(16.0)
                .py(12.0)
                .gap(10.0)
                .items_center()
                .radius(t.r_card)
                .fill(if as_owner { t.err_soft } else { t.card })
                .border(1.0, if as_owner { t.err.alpha(0.55) } else { t.hair })
                .hover_fill(if as_owner { t.err_soft } else { k.c.hover })
                .child(checkbox_box(as_owner, k, t))
                .child(
                    col()
                        .grow(1.0)
                        .min_w(0.0)
                        .gap(4.0)
                        .child(
                            text("Sign in as me (owner)")
                                .font(k.ty.ui_medium)
                                .color(if as_owner { t.err } else { t.text }),
                        )
                        .child(
                            text("Pair your own phone, tablet, or secondary desktop with full owner access.")
                                .font(k.ty.ui)
                                .color(t.muted)
                                .wrap()
                                .a11y_hidden(),
                        ),
                ),
            "Sign in as me (owner)",
            Some("Pair your own phone, tablet, or secondary desktop with full owner access."),
            as_owner,
            k,
            |st: &mut DesktopState| {
                st.invite_as_owner = !st.invite_as_owner;
            },
        );
        body = body.child(owner_toggle);
    }

    if as_owner {
        body = body.child(
            col()
                .key("invite-owner-warning")
                .w_full()
                .min_w(0.0)
                .padding(16.0)
                .gap(4.0)
                .radius(t.r_card)
                .fill(t.err_soft)
                .border(1.0, t.err.alpha(0.65))
                .child(
                    row()
                        .gap(10.0)
                        .items_center()
                        .child(icons::svg(&icons::ALERT, 13.5, t.err))
                        .child(
                            text("OWNER ACCESS WARNING")
                                .font(k.ty.small_medium)
                                .color(t.err),
                        ),
                )
                .child(
                    text("Anyone who redeems this code receives full owner privileges: all sessions, approvals, settings, providers, and user management. Only use this for your own devices.")
                        .font(k.ty.ui)
                        .color(t.text)
                        .wrap(),
                ),
        );
    } else if collab {
        // Role selector (collaboration mode only, matching web/sheets/people.js, X-15)
        let role_row = row()
            .key("invite-role-row")
            .w_full()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap(10.0)
            .child(text("Role").font(k.ty.ui_medium).color(t.text))
            .child(
                row()
                    .gap(10.0)
                    .flex_wrap()
                    .child(
                        pill_choice(
                            "invite-role-steer",
                            "Can steer",
                            !role_is_viewer,
                            k,
                            t,
                            |st| {
                                st.invite_role = "guest".to_string();
                            },
                        )
                        .min_h(38.0)
                        .items_center(),
                    )
                    .child(
                        pill_choice(
                            "invite-role-view",
                            "View only",
                            role_is_viewer,
                            k,
                            t,
                            |st| {
                                st.invite_role = "viewer".to_string();
                            },
                        )
                        .min_h(38.0)
                        .items_center(),
                    ),
            );

        // Scope selector
        let scope_label = match active_cid {
            Some(cid) => format!("Only this session (#{cid})"),
            None => "Only this session (none active)".to_string(),
        };
        let scope_row = row()
            .key("invite-scope-row")
            .w_full()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap(10.0)
            .child(text("Scope").font(k.ty.ui_medium).color(t.text))
            .child(
                row()
                    .gap(10.0)
                    .flex_wrap()
                    .child(
                        pill_choice(
                            "invite-scope-all",
                            "Every session",
                            !scope_session,
                            k,
                            t,
                            |st| {
                                st.invite_scope_session = false;
                            },
                        )
                        .min_h(38.0)
                        .items_center(),
                    )
                    .child(
                        pill_choice(
                            "invite-scope-one",
                            &scope_label,
                            scope_session,
                            k,
                            t,
                            move |st| {
                                if active_cid.is_some() {
                                    st.invite_scope_session = true;
                                } else {
                                    st.app.push_notice(
                                        "info",
                                        "Open a session first to scope an invite",
                                    );
                                }
                            },
                        )
                        .min_h(38.0)
                        .items_center(),
                    ),
            );

        body = body.child(role_row).child(scope_row);
    }

    // Duration selector (hidden for owner pairing, matching web/sheets/people.js)
    if !as_owner {
        let durations: &[(&str, u32)] = &[("15m", 15), ("1h", 60), ("1d", 1440), ("1w", 10080)];
        let mut dur_pills = row().gap(10.0).flex_wrap();
        for &(lbl, mins) in durations {
            dur_pills = dur_pills.child(
                pill_choice(
                    &format!("invite-dur-{mins}"),
                    lbl,
                    minutes == mins,
                    k,
                    t,
                    move |st| {
                        st.invite_minutes = mins;
                    },
                )
                .min_h(38.0)
                .items_center(),
            );
        }
        body = body.child(
            row()
                .key("invite-duration-row")
                .w_full()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap(10.0)
                .child(text("Duration").font(k.ty.ui_medium).color(t.text))
                .child(dur_pills),
        );
    }

    let footer = super::action_footer(t)
        .key("invite-actions-row")
        .child(icon_secondary_button(
            &icons::USERS,
            "Manage People",
            k,
            t,
            |st| {
                st.open_overlay(Overlay::People);
                st.send_command(BackendCommand::ListUsers);
            },
        ))
        .child(icon_primary_button(
            &icons::QR_CODE,
            "Generate invite & QR",
            k,
            t,
            |st| {
                st.create_current_invite();
            },
        ));

    let card = col()
        .w_full()
        .child(header)
        .child(super::scroll_body("invite-scroll", 650.0, body, k))
        .child(footer);

    push_modal(
        overlays,
        "invite-modal",
        800.0,
        820.0,
        false,
        t,
        card,
        close_parity_overlay,
    );
}

pub(super) fn push_people(overlays: &mut Vec<El>, s: &DesktopState, k: &Kit, t: &PocketTokens) {
    let online_count = s.app.users.iter().filter(|u| u.online).count();
    let header = parity_modal_header_with_actions(
        &icons::USERS,
        t.brand,
        "People & Access",
        Some(&format!("{} people · {online_count} online", s.app.users.len())),
        vec![
            icon_secondary_button(&icons::RELOAD, "Refresh", k, t, |st| {
                st.send_command(BackendCommand::ListUsers);
            }),
            icon_primary_button(&icons::PLUS, "Create Invite", k, t, |st| {
                st.open_overlay(Overlay::Invite);
            }),
        ],
        k,
    );

    let mut sorted: Vec<&PersonSummary> = s.app.users.iter().collect();
    sorted.sort_by(|a, b| {
        b.online
            .cmp(&a.online)
            .then_with(|| a.name.to_ascii_lowercase().cmp(&b.name.to_ascii_lowercase()))
    });

    let is_owner = s.app.user.role.eq_ignore_ascii_case("owner") || s.app.user.role.is_empty();
    let mut list_inner = super::sections();

    if sorted.is_empty() {
        list_inner = list_inner.child(empty_state_box(
            "No collaborators yet",
            "Create an invite link to bring someone else into Pi Pocket.",
            k,
            t,
        ));
    } else {
        for person in sorted {
            let is_self = person.id == s.app.user.id;
            let person_is_owner = person.role.eq_ignore_ascii_case("owner");
            let person_is_viewer = person.role.eq_ignore_ascii_case("viewer");
            let scope_text = match person.sessions.as_ref() {
                None => "All sessions".to_string(),
                Some(list) => format!("{} session(s)", list.len()),
            };
            let (role_fg, role_bg) = if person_is_owner {
                (t.brand, t.brand_soft)
            } else if person_is_viewer {
                (t.muted, t.well)
            } else {
                (t.ok, t.ok_soft)
            };

            let avatar_with_status = el()
                .size(32.0, 32.0)
                .child(render_avatar_circle(
                    s,
                    format!("person-avatar-{}", person.id),
                    &person.id,
                    &person.name,
                    person.avatar,
                    32.0,
                    t.hair_strong,
                    t,
                ))
                .child(
                    el().size(9.0, 9.0)
                        .radius(t.r_pill)
                        .fill(if person.online { t.ok } else { t.faint })
                        .border(1.5, t.card)
                        .absolute(23.0, 23.0),
                );

            let mut card_row = col()
                .key(format!("person-row-{}", person.id))
                .w_full()
                .padding(16.0)
                .gap(12.0)
                .radius(t.r_card)
                .fill(t.card)
                .border(1.0, t.hair)
                .child(
                    row()
                        .w_full()
                        .gap(10.0)
                        .items_center()
                        .child(avatar_with_status)
                        .child(
                            col()
                                .grow(1.0)
                                .min_w(0.0)
                                .gap(3.0)
                                .child(
                                    text(if is_self {
                                        format!("{} (you)", person.name)
                                    } else {
                                        person.name.clone()
                                    })
                                    .font(k.ty.body_medium)
                                    .color(t.text)
                                    .truncate(),
                                )
                                .child(text(scope_text).font(k.ty.ui).color(t.muted)),
                        )
                        .child(badge_pill(&person.role, role_fg, role_bg, k, t)),
                );

            if is_owner && !is_self && !person_is_owner {
                let uid_role = person.id.clone();
                let next_role = if person_is_viewer { "guest" } else { "viewer" };
                let role_btn_label = if person_is_viewer {
                    "Allow steering"
                } else {
                    "Make view only"
                };

                let mut actions =
                    row()
                        .w_full()
                        .gap(10.0)
                        .flex_wrap()
                        .items_center()
                        .child(secondary_button(role_btn_label, k, t, move |st| {
                            st.send_command(BackendCommand::UpdateUser {
                                user_id: uid_role.clone(),
                                patch: json!({ "role": next_role }),
                            });
                        }));

                if person.sessions.is_some() {
                    let uid_all = person.id.clone();
                    actions = actions.child(secondary_button("Allow all sessions", k, t, move |st| {
                        st.send_command(BackendCommand::UpdateUser {
                            user_id: uid_all.clone(),
                            patch: json!({ "sessions": Value::Null }),
                        });
                    }));
                }

                let uid_rm = person.id.clone();
                actions = actions.child(el().grow(1.0)).child(icon_danger_button(
                    format!("person-remove-{uid_rm}"),
                    &icons::TRASH,
                    "Remove",
                    k,
                    t,
                    move |st| {
                        st.send_command(BackendCommand::RemoveUser {
                            user_id: uid_rm.clone(),
                        });
                    },
                ));

                card_row = card_row.child(actions);
            }

            list_inner = list_inner.child(card_row);
        }
    }

    let card = col().w_full().child(header).child(super::scroll_body(
        "people-scroll",
        600.0,
        list_inner,
        k,
    ));

    push_modal(
        overlays,
        "people-modal",
        800.0,
        740.0,
        false,
        t,
        card,
        close_parity_overlay,
    );
}

#[cfg(test)]
mod t135_tests {
    use pp_protocol::types::InviteResponse;
    use pp_state::ConnectionStatus;
    use rune::{A11yAuditRule, Env, Runtime};
    use serde_json::Value;
    use tokio::sync::mpsc::{UnboundedReceiver, unbounded_channel};

    use crate::app_state::{DesktopState, Overlay};
    use crate::text_flow::check::assert_no_horizontal_overflow;
    use crate::worker::{BackendCommand, BackendEvent};

    const VIEW: (f32, f32) = (1280.0, 800.0);

    #[inline(never)]
    fn invite_local_state() -> (DesktopState, UnboundedReceiver<BackendCommand>) {
        let (tx, rx) = unbounded_channel();
        let mut st = DesktopState::new_with_demo(Some(tx), None, true);
        st.apply_scene("chat");
        st.app.demo_mode = false;
        st.app.server_url = "http://127.0.0.1:8787".into();
        st.app.connection = ConnectionStatus::Connected {
            url: st.app.server_url.clone(),
        };
        st.app.connection_id = Some("conn-1".into());
        st.app.user.id = "u-owner".into();
        st.app.user.role = "owner".into();
        st.access_mode = "local".into();
        st.app.active_invite = Some(InviteResponse {
            code: "1234567890".into(),
            minutes: 60,
            url: "http://127.0.0.1:8787/join/1234567890".into(),
            local: true,
            svg: None,
            ..InviteResponse::default()
        });
        st.overlay = Some(Overlay::Invite);
        (st, rx)
    }

    fn settle(rt: &mut Runtime<DesktopState>, clock: &mut f64) {
        for _ in 0..4 {
            *clock += 0.25;
            rt.frame(*clock);
        }
    }

    fn is_descendant_of(all: &[rune::ElementInfo], mut idx: usize, anc: usize) -> bool {
        if idx == anc {
            return true;
        }
        while let Some(p) = all[idx].parent {
            if p == anc {
                return true;
            }
            idx = p;
        }
        false
    }

    fn find_invite_switch_button(rt: &Runtime<DesktopState>, label: &str) -> rune::ElementInfo {
        let all = rt.elements();
        let warn_idx = all
            .iter()
            .position(|e| !e.exiting && e.key.as_deref() == Some("invite-local-warning"))
            .expect("invite-local-warning rendered");
        all.iter()
            .enumerate()
            .find(|(idx, e)| {
                !e.exiting
                    && e.role == "button"
                    && is_descendant_of(&all, *idx, warn_idx)
                    && e.accessible_name.as_deref().or(e.label.as_deref()) == Some(label)
            })
            .map(|(_, e)| e.clone())
            .unwrap_or_else(|| panic!("expected Invite switch button `{label}`"))
    }

    fn find_a11y_button<'a>(node: &'a Value, name: &str) -> Option<&'a Value> {
        if node.get("role").and_then(Value::as_str) == Some("button")
            && node.get("name").and_then(Value::as_str) == Some(name)
        {
            return Some(node);
        }
        node.get("children")
            .and_then(Value::as_array)
            .and_then(|kids| kids.iter().find_map(|c| find_a11y_button(c, name)))
    }

    fn drain_access_switches(rx: &mut UnboundedReceiver<BackendCommand>) -> Vec<String> {
        let mut modes = Vec::new();
        while let Ok(cmd) = rx.try_recv() {
            if let BackendCommand::SwitchAccessMode { mode } = cmd {
                modes.push(mode);
            }
        }
        modes
    }

    #[test]
    fn t135_x294_invite_switch_disabled_while_switching() {
        let (st, mut rx) = invite_local_state();
        let mut rt = Runtime::new(st, crate::ui::render_root, VIEW, Env::new(true, 1.0));
        let mut clock = 0.0;
        settle(&mut rt, &mut clock);
        let _ = drain_access_switches(&mut rx);

        // Before a switch starts, both buttons are enabled, focusable, and carry no busy reason.
        for label in ["Switch to LAN", "Switch to Cloudflare"] {
            let btn = find_invite_switch_button(&rt, label);
            assert!(!btn.disabled, "X-294: `{label}` must be enabled before switching");
            assert!(btn.focusable, "X-294: `{label}` must be focusable before switching");
            assert_ne!(
                btn.help.as_deref(),
                Some("A switch is running"),
                "X-294: `{label}` must not show busy reason before switching"
            );
        }

        // Start a switch via "Switch to LAN".
        rt.click_by_role_in("invite-local-warning", "button", "Switch to LAN");
        settle(&mut rt, &mut clock);
        assert_eq!(
            drain_access_switches(&mut rx),
            vec!["lan".to_string()],
            "X-294: pressing Switch to LAN must start a LAN switch"
        );
        assert!(rt.state.access_switching, "X-294: access_switching must be true");
        assert_eq!(rt.state.access_mode, "lan");
        assert!(
            !rt.state.access_switch_from_connect,
            "CONN-FIX-10: switch started from Invite sheet must keep access_switch_from_connect = false"
        );

        // While the switch runs, both buttons must be disabled with reason "A switch is running".
        let a11y: Value = serde_json::from_str(&rt.accessibility_json().to_string())
            .expect("valid accessibility json");
        for label in ["Switch to LAN", "Switch to Cloudflare"] {
            let btn = find_invite_switch_button(&rt, label);
            assert!(
                btn.disabled,
                "X-294: `{label}` must be disabled while access_switching is true"
            );
            assert!(
                !btn.focusable,
                "X-294: disabled `{label}` must not be keyboard focusable"
            );
            assert_eq!(
                btn.help.as_deref(),
                Some("A switch is running"),
                "X-294: disabled `{label}` must expose tooltip reason"
            );
            let node = find_a11y_button(&a11y, label)
                .unwrap_or_else(|| panic!("X-294: `{label}` missing from a11y tree"));
            assert_eq!(
                node.get("description").and_then(Value::as_str),
                Some("A switch is running"),
                "X-294: disabled `{label}` must expose accessible description"
            );
        }

        // Pressing either button while switching must not replace or emit another switch.
        rt.click_by_role_in("invite-local-warning", "button", "Switch to Cloudflare");
        rt.click_by_role_in("invite-local-warning", "button", "Switch to LAN");
        settle(&mut rt, &mut clock);
        assert!(
            drain_access_switches(&mut rx).is_empty(),
            "X-294: pressing Invite switch buttons during a running switch must not send a second SwitchAccessMode"
        );
        assert_eq!(
            rt.state.access_mode, "lan",
            "X-294: running LAN switch must remain active"
        );
        assert!(rt.state.access_switching);

        // Once the switch finishes, both buttons re-enable and work again.
        rt.update(|s, _| {
            s.apply_backend_event(BackendEvent::AccessSwitchEnded {
                mode: "lan".into(),
                message: "Switch stopped".into(),
            });
        });
        settle(&mut rt, &mut clock);
        assert!(!rt.state.access_switching);
        for label in ["Switch to LAN", "Switch to Cloudflare"] {
            let btn = find_invite_switch_button(&rt, label);
            assert!(!btn.disabled, "X-294: `{label}` must re-enable after switch ends");
            assert!(btn.focusable, "X-294: `{label}` must be focusable after switch ends");
            assert!(
                btn.help.is_none(),
                "X-294: `{label}` must clear busy tooltip after switch ends"
            );
        }

        rt.click_by_role_in("invite-local-warning", "button", "Switch to Cloudflare");
        settle(&mut rt, &mut clock);
        assert_eq!(
            drain_access_switches(&mut rx),
            vec!["cloudflare".to_string()],
            "X-294: Switch to Cloudflare must work once the previous switch ends"
        );
        assert!(!rt.state.access_switch_from_connect);

        let bad_a11y: Vec<String> = rt
            .a11y_audit()
            .into_iter()
            .filter(|i| {
                matches!(
                    i.rule,
                    A11yAuditRule::UnnamedControl
                        | A11yAuditRule::FocusRoleMismatch
                        | A11yAuditRule::LabelInNameMismatch
                )
            })
            .map(|i| format!("{i:?}"))
            .collect();
        assert!(
            bad_a11y.is_empty(),
            "X-294: Invite sheet must have zero critical a11y audit issues, got: {bad_a11y:#?}"
        );
        assert_no_horizontal_overflow(&rt, "invite-", "T-135 invite sheet");
    }

    fn a11y19_color_close(a: rune::Color, b: rune::Color) -> bool {
        (a.r - b.r).abs() < 0.02
            && (a.g - b.g).abs() < 0.02
            && (a.b - b.b).abs() < 0.02
            && (a.a - b.a).abs() < 0.02
    }

    fn a11y19_has_kit_focus_ring(
        rt: &mut Runtime<DesktopState>,
        clock: f64,
        ring_color: rune::Color,
    ) -> bool {
        let snap = rt.frame_snapshot(clock);
        snap.snapshot.commands.iter().any(|cmd| {
            matches!(
                cmd,
                rune::PaintCommand::Outline {
                    width,
                    offset,
                    color,
                    ..
                } if (*width - 2.0).abs() < 0.05
                    && (*offset - 2.0).abs() < 0.05
                    && a11y19_color_close(*color, ring_color)
            )
        })
    }

    fn a11y19_press_key(rt: &mut Runtime<DesktopState>, key: rune::Key, clock: &mut f64) {
        rt.key(rune::KeyEvent {
            key,
            mods: rune::Mods::NONE,
        });
        *clock += 0.25;
        rt.frame(*clock);
    }

    #[inline(never)]
    fn a11y19_check_copy_url(in_connect: bool, activate: rune::Key) {
        let mut st = DesktopState::new_with_demo(None, None, true);
        st.apply_scene("chat");
        st.app.demo_mode = false;
        st.app.server_url = "https://pocket.example.test".into();
        st.app.connection = pp_state::ConnectionStatus::Connected {
            url: st.app.server_url.clone(),
        };
        st.app.user.id = "u-me".into();
        st.app.user.role = "owner".into();
        st.app.server_meta.access = Some(pp_protocol::types::ServerAccessInfo {
            mode: "cloudflare".into(),
            url: Some("https://pocket-access.example.test".into()),
        });
        st.app.active_invite = None;
        if in_connect {
            st.overlay = None;
            st.app.active_modal = Some(pp_state::ActiveModal::Connect);
        } else {
            st.app.active_modal = None;
            st.overlay = Some(Overlay::Invite);
        }
        let key = if in_connect {
            "connect-access-copy-url"
        } else {
            "invite-access-copy-url"
        };
        let ring_color = crate::theme_kit::build_kit_cached_for_state(&st).c.border_focus;

        let mut rt = Runtime::new(
            st,
            crate::ui::render_root,
            (1280.0, 800.0),
            Env::new(true, 1.0),
        );
        let mut clock = 0.0;
        settle(&mut rt, &mut clock);

        let el = rt
            .elements()
            .into_iter()
            .find(|e| !e.exiting && e.key.as_deref() == Some(key))
            .unwrap_or_else(|| panic!("X-305: missing `{key}` element"));
        assert_eq!(el.role, "button", "X-305: `{key}` must expose role button");
        assert!(el.focusable, "X-305: `{key}` must be a Tab stop");
        assert!(
            el.target[2] >= 24.0 && el.target[3] >= 24.0,
            "X-305: `{key}` hit target must be >= 24x24 pt, got {}x{}",
            el.target[2],
            el.target[3]
        );
        let name = el.accessible_name.or(el.label).unwrap_or_default();
        assert!(
            name.starts_with("Copy"),
            "X-305: `{key}` accessible name {name:?} must start with \"Copy\""
        );
        let bad: Vec<String> = rt
            .a11y_audit()
            .into_iter()
            .filter(|i| i.key.as_deref() == Some(key))
            .map(|i| format!("{i:?}"))
            .collect();
        assert!(
            bad.is_empty(),
            "X-305: `{key}` must have zero a11y audit issues, got {bad:#?}"
        );

        let mut reached = false;
        for _ in 0..64 {
            a11y19_press_key(&mut rt, rune::Key::Tab, &mut clock);
            if rt.presented_focus_key() == Some(key) {
                reached = true;
                break;
            }
        }
        assert!(
            reached,
            "X-305: Tab must reach `{key}`; last focused = {:?}",
            rt.presented_focus_key()
        );
        clock += 0.25;
        assert!(
            a11y19_has_kit_focus_ring(&mut rt, clock, ring_color),
            "X-305: focused `{key}` must paint the kit focus ring"
        );

        rt.state.app.notices.clear();
        a11y19_press_key(&mut rt, activate.clone(), &mut clock);
        assert!(
            rt.state
                .app
                .notices
                .iter()
                .any(|n| n.message.contains("Copied server access URL")),
            "X-305: {activate:?} on `{key}` must copy URL and push notice, got {:?}",
            rt.state.app.notices
        );
    }

    #[test]
    fn a11y19_x305_copy_url_is_tab_stop_24pt() {
        a11y19_check_copy_url(false, rune::Key::Enter);
        a11y19_check_copy_url(true, rune::Key::Text(" ".into()));
    }
}

#[cfg(test)]
mod a11y22_tests {
    use pp_protocol::types::{InviteResponse, ServerAccessInfo};
    use pp_state::{ActiveModal, ConnectionStatus};
    use rune::{A11yAuditRule, Color, Env, Key, KeyEvent, Mods, PaintCommand, Runtime};

    use crate::app_state::{DesktopState, Overlay};
    use crate::text_flow::check::assert_no_horizontal_overflow;
    use crate::theme_kit::build_kit_cached_for_state;

    const VIEW: (f32, f32) = (1280.0, 800.0);

    fn settle(rt: &mut Runtime<DesktopState>, clock: &mut f64) {
        for _ in 0..4 {
            *clock += 0.25;
            rt.frame(*clock);
        }
    }

    fn press_key(rt: &mut Runtime<DesktopState>, key: Key, clock: &mut f64) {
        rt.key(KeyEvent {
            key,
            mods: Mods::NONE,
        });
        *clock += 0.25;
        rt.frame(*clock);
    }

    fn color_close(a: Color, b: Color) -> bool {
        (a.r - b.r).abs() < 0.02
            && (a.g - b.g).abs() < 0.02
            && (a.b - b.b).abs() < 0.02
            && (a.a - b.a).abs() < 0.02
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

    fn tab_to(rt: &mut Runtime<DesktopState>, target: &str, clock: &mut f64, ring_color: Color) {
        let mut reached = false;
        for _ in 0..96 {
            press_key(rt, Key::Tab, clock);
            if rt.presented_focus_key() == Some(target) {
                reached = true;
                break;
            }
        }
        assert!(
            reached,
            "X-318: Tab must reach `{target}`; last focused = {:?}",
            rt.presented_focus_key()
        );
        *clock += 0.25;
        assert!(
            has_kit_focus_ring(rt, *clock, ring_color),
            "X-318: focused `{target}` must paint the kit focus ring"
        );
    }

    fn assert_copy_button(rt: &Runtime<DesktopState>, key: &str, expected_prefix: &str) {
        let el = rt
            .elements()
            .into_iter()
            .find(|e| !e.exiting && e.key.as_deref() == Some(key))
            .unwrap_or_else(|| panic!("X-318: missing live element `{key}`"));
        assert_eq!(el.role, "button", "X-318: `{key}` must expose role button");
        assert!(el.focusable, "X-318: `{key}` must be a Tab stop");
        assert!(
            el.target[2] >= 24.0 && el.target[3] >= 24.0,
            "X-318: `{key}` hit target must be >= 24x24 pt, got {}x{}",
            el.target[2],
            el.target[3]
        );
        let name = el.accessible_name.or(el.label).unwrap_or_default();
        assert!(
            name.starts_with(expected_prefix),
            "X-318: `{key}` name {name:?} must start with {expected_prefix:?}"
        );
        let bad: Vec<String> = rt
            .a11y_audit()
            .into_iter()
            .filter(|i| {
                i.key.as_deref() == Some(key)
                    && matches!(
                        i.rule,
                        A11yAuditRule::UnnamedControl
                            | A11yAuditRule::LabelInNameMismatch
                            | A11yAuditRule::SmallTarget
                            | A11yAuditRule::FocusRoleMismatch
                    )
            })
            .map(|i| format!("{i:?}"))
            .collect();
        assert!(
            bad.is_empty(),
            "X-318: `{key}` must have zero a11y audit issues, got {bad:#?}"
        );
    }

    #[inline(never)]
    fn check_invite_copy_buttons() {
        let mut st = DesktopState::new_with_demo(None, None, true);
        st.apply_scene("chat");
        st.app.demo_mode = false;
        st.app.server_url = "https://pocket.example.test".into();
        st.app.connection = ConnectionStatus::Connected {
            url: st.app.server_url.clone(),
        };
        st.app.user.id = "u-me".into();
        st.app.user.role = "owner".into();
        st.app.server_meta.access = Some(ServerAccessInfo {
            mode: "cloudflare".into(),
            url: Some("https://pocket-access.example.test".into()),
        });
        st.access_switch_error = Some((
            "Run manually in terminal".into(),
            Some("pi-pocket --access lan".into()),
        ));
        st.app.active_invite = Some(InviteResponse {
            code: "1234567890".into(),
            minutes: 60,
            url: "https://pocket-access.example.test/join/1234567890".into(),
            local: false,
            svg: None,
            alternatives: vec!["http://192.168.1.50:8787/join/1234567890".into()],
            ..InviteResponse::default()
        });
        st.overlay = Some(Overlay::Invite);
        let ring_color = build_kit_cached_for_state(&st).c.border_focus;

        let mut rt = Runtime::new(st, crate::ui::render_root, VIEW, Env::new(true, 1.0));
        let mut clock = 0.0;
        settle(&mut rt, &mut clock);

        assert_copy_button(&rt, "invite-access-copy-url", "Copy");
        assert_copy_button(&rt, "invite-access-copy-cmd", "Copy cmd");
        assert_copy_button(&rt, "invite-copy-code", "Copy code");
        assert_copy_button(&rt, "invite-copy-url", "Copy link");
        assert_copy_button(&rt, "invite-alt-copy-0", "Copy");
        assert_no_horizontal_overflow(&rt, "invite-", "A11Y-22 invite modal");

        for (key, activate, notice) in [
            ("invite-access-copy-cmd", Key::Enter, "Copied CLI command"),
            ("invite-copy-code", Key::Enter, "Copied invite code"),
            ("invite-copy-url", Key::Text(" ".into()), "Copied invite link"),
            ("invite-alt-copy-0", Key::Enter, "Copied LAN invite link"),
        ] {
            tab_to(&mut rt, key, &mut clock, ring_color);
            rt.state.app.notices.clear();
            press_key(&mut rt, activate.clone(), &mut clock);
            assert!(
                rt.state.app.notices.iter().any(|n| n.message.contains(notice)),
                "X-318: {activate:?} on `{key}` must push notice {notice:?}, got {:?}",
                rt.state.app.notices
            );
        }
    }

    #[inline(never)]
    fn check_connect_copy_cmd_button() {
        let mut st = DesktopState::new_with_demo(None, None, true);
        st.apply_scene("chat");
        st.app.demo_mode = false;
        st.app.server_url = "https://pocket.example.test".into();
        st.app.connection = ConnectionStatus::Connected {
            url: st.app.server_url.clone(),
        };
        st.app.user.id = "u-me".into();
        st.app.user.role = "owner".into();
        st.access_switch_error = Some((
            "Run manually in terminal".into(),
            Some("pi-pocket --access cloudflare".into()),
        ));
        st.app.active_modal = Some(ActiveModal::Connect);
        let ring_color = build_kit_cached_for_state(&st).c.border_focus;

        let mut rt = Runtime::new(st, crate::ui::render_root, VIEW, Env::new(true, 1.0));
        let mut clock = 0.0;
        settle(&mut rt, &mut clock);

        assert_copy_button(&rt, "connect-access-copy-cmd", "Copy cmd");
        tab_to(&mut rt, "connect-access-copy-cmd", &mut clock, ring_color);
        rt.state.app.notices.clear();
        press_key(&mut rt, Key::Text(" ".into()), &mut clock);
        assert!(
            rt.state
                .app
                .notices
                .iter()
                .any(|n| n.message.contains("Copied CLI command")),
            "X-318: Space on `connect-access-copy-cmd` must copy CLI command, got {:?}",
            rt.state.app.notices
        );
    }

    #[test]
    fn a11y22_x318_invite_copy_buttons_are_tab_stops_24pt() {
        check_invite_copy_buttons();
        check_connect_copy_cmd_button();
    }

    #[inline(never)]
    fn a11y25_sm08_check_invite_chips_and_qr() {
        let mut st = DesktopState::new_with_demo(None, None, true);
        st.apply_scene("chat");
        st.app.demo_mode = false;
        st.app.server_url = "https://pocket.example.test".into();
        st.app.connection = ConnectionStatus::Connected {
            url: st.app.server_url.clone(),
        };
        st.app.user.id = "u-me".into();
        st.app.user.role = "owner".into();
        // Enable collaboration mode (`server_meta.extra["collab"] >= 2`) so role & scope chips
        // render, matching real multi-user server data.
        st.app
            .server_meta
            .extra
            .insert("collab".into(), serde_json::json!(5));
        st.app.users = vec![
            pp_protocol::types::UserSummary {
                id: "u-me".into(),
                name: "Owner".into(),
                role: "owner".into(),
                avatar: None,
                online: true,
                last_seen: None,
                sessions: None,
            },
            pp_protocol::types::UserSummary {
                id: "u-guest".into(),
                name: "Guest".into(),
                role: "guest".into(),
                avatar: None,
                online: false,
                last_seen: None,
                sessions: None,
            },
        ];
        st.invite_as_owner = false;
        let qr_px = rune::Pixels::from_rgba(4, 4, vec![255u8; 4 * 4 * 4]);
        st.invite_qr_pixels = Some(("1234567890".into(), qr_px));
        st.app.active_invite = Some(InviteResponse {
            code: "1234567890".into(),
            minutes: 60,
            url: "https://pocket.example.test/join/1234567890".into(),
            local: false,
            svg: None,
            alternatives: Vec::new(),
            ..InviteResponse::default()
        });
        st.overlay = Some(Overlay::Invite);

        let mut rt = Runtime::new(st, crate::ui::render_root, VIEW, Env::new(true, 1.0));
        let mut clock = 0.0;
        settle(&mut rt, &mut clock);

        let chip_keys = [
            "invite-role-steer",
            "invite-role-view",
            "invite-scope-all",
            "invite-scope-one",
            "invite-dur-15",
            "invite-dur-60",
            "invite-dur-1440",
            "invite-dur-10080",
        ];
        let els = rt.elements();
        for key in chip_keys {
            let el = els
                .iter()
                .find(|e| !e.exiting && e.key.as_deref() == Some(key))
                .unwrap_or_else(|| panic!("SM-08: missing invite chip `{key}`"));
            assert!(
                el.target[2] >= 24.0 && el.target[3] >= 24.0,
                "SM-08: `{key}` hit target must be >= 24x24 pt, got {}x{}",
                el.target[2],
                el.target[3]
            );
            assert!(el.focusable, "SM-08: `{key}` must stay focusable");
        }

        let qr_el = els
            .iter()
            .find(|e| !e.exiting && e.key.as_deref() == Some("invite-qr-image"))
            .expect("SM-08: missing `invite-qr-image`");
        assert_eq!(
            qr_el.accessible_name.as_deref().or(qr_el.label.as_deref()),
            Some("QR code for the invite link"),
            "SM-08: `invite-qr-image` must be named \"QR code for the invite link\""
        );

        let bad: Vec<String> = rt
            .a11y_audit()
            .into_iter()
            .filter(|i| {
                let k = i.key.as_deref().unwrap_or("");
                chip_keys.contains(&k) || k == "invite-qr-image"
            })
            .map(|i| format!("{i:?}"))
            .collect();
        assert!(
            bad.is_empty(),
            "SM-08: invite chips and QR image must have zero a11y audit issues, got {bad:#?}"
        );
    }

    #[test]
    fn a11y25_sm08_invite_chips_24pt_and_qr_named() {
        a11y25_sm08_check_invite_chips_and_qr();
    }
}

