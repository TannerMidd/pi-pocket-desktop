use super::widgets::{seg_btn, small_action_btn};
use crate::{
    app_state::{DesignPick, DesktopState, RenderSpec},
    text_flow::TextFlow,
    theme_kit::PocketTokens,
    ui::{icons, sheets_settings::widgets::kit_focus_ring_inset},
};
use rune::{El, SurfaceFit, col, el, row, text};
use rune_kit::{Kit, TextInput};
use serde_json::json;

pub(super) fn start_button(k: &Kit, t: &PocketTokens) -> El {
    small_action_btn(
        "design-live-start",
        &icons::GLOBE,
        "Run",
        true,
        k,
        t,
        |st| st.start_design_live(),
    )
}

pub(super) fn stage(s: &DesktopState, spec: &RenderSpec, k: &Kit, t: &PocketTokens) -> Option<El> {
    let live = s.design.render.live.as_ref()?;
    let serial = live.serial;
    if !s.design_render_available()
        || !s.design_system_can_edit()
        || !live.matches(spec, s.design.render.present)
    {
        return Some(
            el().key(format!("design-live-end-{serial}"))
                .on_mount(move |st: &mut DesktopState, _| st.stop_design_live(serial)),
        );
    }
    let mut stage = col()
        .key(format!("design-live-stage-{serial}"))
        .w_full()
        .h_full()
        .min_w(0.0)
        .min_h(0.0)
        .center()
        .on_unmount(move |st: &mut DesktopState, _| st.stop_design_live(serial));
    if live.needs_sync(spec) {
        stage = stage.child(
            el().key("design-live-sync")
                .size(0.0, 0.0)
                .on_mount(move |st: &mut DesktopState, _| st.sync_design_live(serial)),
        );
    }
    if let Some(frame) = &live.frame {
        let css = [
            frame.snapshot.frame.css_width as f32,
            frame.snapshot.frame.css_height as f32,
        ];
        let picture = el()
            .key("design-live-page")
            .w_full()
            .h_full()
            .role("region")
            .label(if live.inspect.is_some() {
                "Pick an element. Enter selects the center."
            } else {
                "Interactive Design preview"
            })
            .pixels_fit(frame.image.pixels(), SurfaceFit::Fit);
        let input =
            super::live_input::attach(picture, serial, css, live.inspect.is_some(), live.present);
        stage = stage.child(kit_focus_ring_inset(input, k));
    } else {
        stage = stage.child(
            text("Starting live preview…")
                .font(k.ty.small)
                .color(t.muted),
        );
    }
    Some(stage)
}

pub(super) fn controls(s: &DesktopState, spec: &RenderSpec, k: &Kit, t: &PocketTokens) -> El {
    let Some(live) = s.design.render.live.as_ref() else {
        return el();
    };
    let serial = live.serial;
    let mut bar = row()
        .w_full()
        .min_w(0.0)
        .gap(5.0)
        .items_center()
        .flex_wrap()
        .child(small_action_btn(
            "design-live-stop",
            &icons::STOP,
            "Stop",
            true,
            k,
            t,
            move |st| st.stop_design_live(serial),
        ));
    if live.frame.is_none() || !live.matches(spec, false) {
        return bar;
    }
    for (mode, label) in [
        (None, "Interact"),
        (Some(DesignPick::Inspect), "Inspect"),
        (Some(DesignPick::Comment), "Comment"),
        (Some(DesignPick::Text), "Pick text"),
    ] {
        bar = bar.child(seg_btn(
            format!("design-live-mode-{label}"),
            label,
            live.inspect == mode,
            k,
            t,
            move |st| st.design_live_mode(serial, mode),
        ));
    }
    let comments = spec
        .request
        .id
        .as_ref()
        .and_then(|id| s.design.detail_by_key.get(&(spec.room, id.clone())));
    if let Some(detail) = comments {
        let pins = detail
            .comments
            .iter()
            .filter(|c| {
                !c.is_resolved()
                    && Some(c.version) == spec.request.version
                    && !c.target.selector.is_empty()
            })
            .take(100)
            .enumerate()
            .map(|(i, c)| {
                let mut item = json!({"selector":c.target.selector,"label":i+1,"reveal":i==0});
                if let Some(pid) = &c.target.pid {
                    item["pid"] = json!(pid);
                }
                item
            })
            .collect::<Vec<_>>();
        if !pins.is_empty() || live.highlighted {
            let show = !live.highlighted;
            let targets = if show { pins } else { Vec::new() };
            bar = bar.child(seg_btn(
                "design-live-pins",
                "Pins",
                !show,
                k,
                t,
                move |st| {
                    st.design_live_command(serial, json!({"type":"highlight","targets":targets}));
                },
            ));
        }
    }
    let mut body = col().w_full().min_w(0.0).gap(5.0).child(bar);
    if let Some((id, target)) = &s.design.render.selected
        && *id == serial
    {
        body = body.child(
            text(format!(
                "{} · {}",
                target.selector,
                target.text.chars().take(160).collect::<String>()
            ))
            .key("design-live-selection")
            .font(k.ty.small)
            .color(t.text)
            .w_full()
            .flow(),
        );
    }
    if live.saved {
        body = body.child(
            text("Page state saved")
                .key("design-live-saved")
                .font(k.ty.small)
                .color(t.muted),
        );
    }
    if let Some(prompt) = live.follow_up.as_ref() {
        body = body
            .child(
                text(prompt)
                    .key("design-live-prompt")
                    .font(k.ty.small)
                    .color(t.text)
                    .w_full()
                    .flow(),
            )
            .child(small_action_btn(
                "design-live-insert",
                &icons::SEND,
                "Copy to composer",
                false,
                k,
                t,
                move |st| insert_follow_up(st, serial),
            ));
    }
    let path = TextInput::new(&s.design.render.page)
        .label("Bundle page path")
        .placeholder("Bundle page, e.g. about.html")
        .width(None)
        .on_edit(|st: &mut DesktopState| &mut st.design.render.page)
        .build(k)
        .key("design-live-path");
    body.child(
        row()
            .w_full()
            .min_w(0.0)
            .gap(5.0)
            .items_center()
            .child(col().min_w(0.0).grow(1.0).child(path))
            .child(small_action_btn(
                "design-live-goto",
                &icons::CHEVRON_RIGHT,
                "Go",
                false,
                k,
                t,
                move |st| {
                    let page = st.design.render.page.text.trim();
                    let command = json!({"type":"goto","page":(!page.is_empty()).then_some(page)});
                    st.design_live_command(serial, command);
                },
            )),
    )
}

fn insert_follow_up(st: &mut DesktopState, serial: u64) {
    if st.design_system_can_edit()
        && let Some(id) = st.app.active_session
        && !st.is_sending(id)
        && let Some(live) = st
            .design
            .render
            .live
            .as_mut()
            .filter(|l| l.serial == serial)
        && let Some(prompt) = live.follow_up.take()
    {
        st.insert_into_composer(prompt);
    }
}

pub(super) fn text_controls(serial: u64, k: &Kit, t: &PocketTokens) -> El {
    row()
        .w_full()
        .min_w(0.0)
        .gap(6.0)
        .flex_wrap()
        .child(small_action_btn(
            "design-live-preview-text",
            &icons::EDIT,
            "Preview text",
            false,
            k,
            t,
            move |st| st.preview_design_text(serial),
        ))
        .child(small_action_btn(
            "design-live-revert-text",
            &icons::RELOAD,
            "Revert all previews",
            false,
            k,
            t,
            move |st| {
                st.design_live_command(serial, json!({"type":"edit-text","revert":true}));
            },
        ))
}

#[cfg(test)]
mod follow_up_tests;
