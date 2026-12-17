
use rune::{
    El, ScrollSpec, col, row, text,
};
use rune_kit::{Kit, ScrollBar};
use serde_json::Value;

use crate::app_state::DesktopState;
use crate::theme_kit::PocketTokens;
use crate::ui::icons;

use crate::ui::overlays::{
    badge_pill, push_modal,
};

use super::widgets::{empty_state_box, parity_modal_header, icon_primary_button, icon_danger_button, kv_line};
use super::close_parity_overlay;

pub(super) fn push_trust(overlays: &mut Vec<El>, s: &DesktopState, k: &Kit, t: &PocketTokens) {
    let room = s.app.active_room();
    let header = parity_modal_header(
        &icons::SHIELD,
        t.brand,
        "Project Trust",
        room.map(|r| r.header.cwd.as_str()),
        t,
    );

    let mut body = col().w_full().padding(16.0).gap(12.0);
    if let Some(room) = room {
        if let Some(trust) = room.trust.as_ref() {
            let trusted = trust
                .get("trusted")
                .and_then(Value::as_bool)
                .or_else(|| {
                    trust
                        .get("status")
                        .and_then(Value::as_str)
                        .map(|s| s.eq_ignore_ascii_case("trusted"))
                });
            let (badge_lbl, fg, bg) = match trusted {
                Some(true) => ("Trusted", t.ok, t.ok_soft),
                Some(false) => ("Untrusted", t.warn, t.warn_soft),
                None => ("Configured", t.link, t.card),
            };
            let reason = trust
                .get("reason")
                .or_else(|| trust.get("message"))
                .and_then(Value::as_str);

            let mut info_card = col()
                .w_full()
                .min_w(0.0)
                .padding(12.0)
                .gap(8.0)
                .radius(t.r_card)
                .fill(t.card)
                .border(1.0, fg.alpha(0.4))
                .child(
                    row()
                        .w_full()
                        .items_center()
                        .justify_between()
                        .child(
                            row()
                                .gap(6.0)
                                .items_center()
                                .child(icons::svg(&icons::SHIELD, 14.0, fg))
                                .child(
                                    text("Workspace Skills & Project Settings")
                                        .font(k.ty.ui_medium)
                                        .color(t.text),
                                ),
                        )
                        .child(badge_pill(badge_lbl, fg, bg, k, t)),
                );

            if let Some(r) = reason {
                info_card = info_card.child(
                    col()
                        .w_full()
                        .min_w(0.0)
                        .child(text(r).font(k.ty.small).color(t.muted).wrap()),
                );
            }

            if let Some(skills) = trust.get("skills").and_then(Value::as_array)
                && !skills.is_empty()
            {
                let names: Vec<String> = skills
                    .iter()
                    .filter_map(|v| {
                        v.as_str()
                            .map(String::from)
                            .or_else(|| v.get("name").and_then(Value::as_str).map(String::from))
                    })
                    .collect();
                if !names.is_empty() {
                    info_card = info_card.child(kv_line("Skills", &names.join(", "), k, t));
                }
            }

            let pretty = serde_json::to_string_pretty(trust).unwrap_or_default();
            body = body.child(info_card).child(
                col()
                    .w_full()
                    .min_w(0.0)
                    .padding(10.0)
                    .gap(4.0)
                    .radius(t.r_card)
                    .fill(t.well)
                    .border(1.0, t.hair)
                    .child(text("TRUST DETAILS").font(k.ty.small_medium).color(t.faint))
                    .child(text(pretty).font(k.ty.mono).color(t.muted).wrap()),
            );
        } else {
            body = body.child(empty_state_box(
                "No project trust metadata",
                "This workspace has no untrusted local skills or settings reported by the server.",
                k,
                t,
            ));
        }

        let has_trust_cmd = s
            .app
            .server_meta
            .extension_commands
            .iter()
            .any(|c| c.name.eq_ignore_ascii_case("trust"));
        if has_trust_cmd {
            body = body.child(
                row()
                    .w_full()
                    .gap(8.0)
                    .justify_end()
                    .child(icon_danger_button(&icons::ALERT, "Distrust Project", k, t, |st| {
                        st.execute_slash_command("/trust distrust");
                        close_parity_overlay(st);
                    }))
                    .child(icon_primary_button(&icons::SHIELD, "Trust Project", k, t, |st| {
                        st.execute_slash_command("/trust trust");
                        close_parity_overlay(st);
                    })),
            );
        }
    } else {
        body = body.child(empty_state_box(
            "No active session",
            "Open a session to inspect workspace project trust.",
            k,
            t,
        ));
    }

    let card = col().w_full().child(header).child(
        col()
            .key("trust-scroll")
            .w_full()
            .h(360.0)
            .min_h(0.0)
            .scroll(ScrollSpec::default())
            .child(body)
            .scroll_bar(k),
    );

    push_modal(
        overlays,
        "project-trust",
        560.0,
        490.0,
        false,
        t,
        card,
        close_parity_overlay,
    );
}

