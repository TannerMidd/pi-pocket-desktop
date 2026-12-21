//! Read-only renderer frames. A pick always starts from the displayed, unmodified frame.
use super::widgets::{seg_btn, small_action_btn};
use crate::app_state::{DesignFrame, DesignPick, DesignSlot, DesignZoom, DesktopState, RenderSpec};
use crate::text_flow::TextFlow;
use crate::theme_kit::{PocketScrollBar, PocketTokens};
use crate::ui::icons;
use crate::ui::sheets_settings::widgets::kit_focus_ring_inset;
use pp_protocol::types::{ConversationId, DesignArtifactSummary, DesignComponentSpec, DesignPoint};
use rune::{Color, Cursor, Drag, El, Key, KeyEvent, Phase, SurfaceFit, Tx, col, el, row, text};
use rune_kit::Kit;
use serde_json::Value;

#[derive(Clone, Copy)]
struct Fit {
    sx: f32,
    sy: f32,
    x: f32,
    y: f32,
    width: f32,
    height: f32,
}

impl Fit {
    fn new(size: [f32; 2], [width, height]: [f32; 2]) -> Option<Self> {
        let ([x, y, w, h], _) = SurfaceFit::Fit.placement(
            rune::SurfacePlace::CENTRED,
            size,
            (width as u32, height as u32),
        )?;
        Some(Self {
            x,
            y,
            sx: w / width,
            sy: h / height,
            width,
            height,
        })
    }

    fn point(&self, x: f32, y: f32) -> Option<DesignPoint> {
        let x = (x - self.x) / self.sx;
        let y = (y - self.y) / self.sy;
        ((0.0..self.width).contains(&x) && (0.0..self.height).contains(&y))
            .then_some(DesignPoint { x, y })
    }

    fn rect(&self, value: &Value, scroll: DesignPoint) -> Option<[f32; 4]> {
        let x = value["x"].as_f64()? as f32 - scroll.x;
        let y = value["y"].as_f64()? as f32 - scroll.y;
        let right = (x + value["width"].as_f64()? as f32).min(self.width);
        let bottom = (y + value["height"].as_f64()? as f32).min(self.height);
        let x = x.max(0.0);
        let y = y.max(0.0);
        (right > x && bottom > y).then_some([
            self.x + x * self.sx,
            self.y + y * self.sy,
            (right - x) * self.sx,
            (bottom - y) * self.sy,
        ])
    }
}

pub(super) fn waiting(s: &DesktopState, spec: RenderSpec, k: &Kit, t: &PocketTokens) -> El {
    let render = &s.design.render;
    let mut body = col()
        .w_full()
        .min_w(0.0)
        .min_h(0.0)
        .grow(1.0)
        .center()
        .padding(10.0)
        .gap(6.0);
    let message = if !s.design_render_available() {
        "Connect to a server to load this preview.".to_string()
    } else if let Some(error) = render.error(&spec) {
        let slot = spec.slot;
        body = body.child(small_action_btn(
            format!("design-retry-{slot:?}"),
            &icons::RELOAD,
            "Retry preview",
            false,
            k,
            t,
            |st| st.design.render.refresh(),
        ));
        format!(
            "Preview unavailable: {}",
            error.chars().take(180).collect::<String>()
        )
    } else {
        if !render.busy(spec.slot) {
            body = body
                .key(format!("design-request-{:?}", spec.slot))
                .on_mount(move |st: &mut DesktopState, _| st.request_design_render(spec.clone()));
        }
        "Loading preview…".into()
    };
    body.child(
        text(message)
            .font(k.ty.small)
            .color(t.muted)
            .w_full()
            .flow(),
    )
}

fn outline(key: String, rect: [f32; 4], color: Color) -> El {
    el().key(key)
        .absolute(rect[0], rect[1])
        .size(rect[2], rect[3])
        .border(2.0, color)
        .fill(color.alpha(0.12))
        .a11y_hidden()
}

fn overlays(
    mut picture: El,
    s: &DesktopState,
    spec: &RenderSpec,
    frame: &DesignFrame,
    fit: Fit,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let snapshot = &frame.snapshot;
    let scroll = snapshot.scroll;
    if let Some(report) = &snapshot.check {
        for (i, finding) in report.findings.iter().enumerate().take(100) {
            let color = if finding.level == "error" {
                t.err
            } else {
                t.warn
            };
            let bounds = finding
                .rect
                .iter()
                .chain(finding.elements.iter().filter_map(|e| e.get("rect")));
            let mut last = None;
            for (j, rect) in bounds
                .filter_map(|r| fit.rect(r, scroll))
                .take(8)
                .enumerate()
            {
                if last == Some(rect) {
                    continue;
                }
                last = Some(rect);
                picture = picture.child(outline(
                    format!("design-finding-bound-{i}-{j}"),
                    rect,
                    color,
                ));
                if j == 0 {
                    picture = picture.child(pin(
                        format!("design-finding-pin-{i}"),
                        i + 1,
                        rect,
                        fit,
                        color,
                        k,
                        t,
                    ));
                }
            }
        }
    } else if let Some(id) = &spec.request.id {
        if let Some(detail) = s.design.detail_by_key.get(&(spec.room, id.clone())) {
            for (i, comment) in detail
                .comments
                .iter()
                .filter(|c| !c.is_resolved() && Some(c.version) == spec.request.version)
                .take(100)
                .enumerate()
            {
                let target = &comment.target;
                let Some(rect) = snapshot
                    .geometry
                    .iter()
                    .find(|item| {
                        target
                            .pid
                            .as_ref()
                            .is_some_and(|p| !p.is_empty() && item.pid.as_ref() == Some(p))
                            || (target.pid.is_none()
                                && !target.selector.is_empty()
                                && target.selector == item.selector)
                    })
                    .and_then(|item| item.rect.as_ref())
                    .and_then(|r| fit.rect(r, scroll))
                else {
                    continue;
                };
                picture = picture.child(pin(
                    format!("design-comment-pin-{i}"),
                    i + 1,
                    rect,
                    fit,
                    t.brand,
                    k,
                    t,
                ));
            }
        }
        if let Some((serial, target)) = &s.design.render.selected
            && *serial == frame.serial
            && let Some(rect) = target.rect.as_ref().and_then(|r| fit.rect(r, scroll))
        {
            picture = picture.child(outline("design-picked-bounds".into(), rect, t.brand));
        }
    }
    picture
}

fn pin(
    key: String,
    number: usize,
    rect: [f32; 4],
    fit: Fit,
    color: Color,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let x = rect[0].min(fit.x + fit.width * fit.sx - 22.0).max(0.0);
    let y = rect[1].min(fit.y + fit.height * fit.sy - 20.0).max(0.0);
    el().key(key)
        .absolute(x, y)
        .size(22.0, 20.0)
        .center()
        .radius(t.r_pill)
        .fill(color)
        .a11y_hidden()
        .child(
            text(number.to_string())
                .font(k.ty.small_medium)
                .color(t.ink_on(color)),
        )
}

pub(super) fn picture(
    s: &DesktopState,
    spec: &RenderSpec,
    frame: &DesignFrame,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let slot = spec.slot;
    let serial = frame.serial;
    let info = &frame.snapshot.frame;
    let css = [info.css_width as f32, info.css_height as f32];
    let mut image = el()
        .key(format!("design-frame-{slot:?}"))
        .pixels_fit(frame.image.pixels(), SurfaceFit::Fit)
        .on_layout_tx(move |st: &mut DesktopState, rect, tx| {
            let size = [rect[2], rect[3]];
            if st.design.render.size.insert(slot, size) == Some(size) {
                tx.live_only();
            }
        });
    if let Some(size) = s.design.render.size.get(&slot)
        && let Some(fit) = Fit::new(*size, css)
    {
        image = overlays(image, s, spec, frame, fit, k, t);
    }
    let zoom = if slot == DesignSlot::Canvas {
        image = kit_focus_ring_inset(
            image
                .role("region")
                .label("Design preview. Pick an element, or press Enter to inspect the center.")
                .focusable(true)
                .focus_on_press()
                .cursor(Cursor::Pointer)
                .hit(),
            k,
        )
        .on_drag(
            move |st: &mut DesktopState, d: &mut Drag, _: &mut Tx| match d.phase {
                Phase::Up => {
                    if !d.cancelled
                        && d.dx.hypot(d.dy) <= 5.0
                        && let Some(point) =
                            Fit::new([d.w, d.h], css).and_then(|fit| fit.point(d.x, d.y))
                    {
                        st.pick_design_point(serial, point);
                    }
                }
                Phase::Down | Phase::Move => {}
            },
        )
        .on_key(move |st: &mut DesktopState, event: &KeyEvent, _: &mut Tx| {
            if event.key != Key::Enter {
                return false;
            }
            st.pick_design_point(
                serial,
                DesignPoint {
                    x: css[0] / 2.0,
                    y: css[1] / 2.0,
                },
            );
            true
        });
        s.design.zoom
    } else {
        DesignZoom::Fit
    };
    let container = el()
        .w_full()
        .h_full()
        .min_w(0.0)
        .min_h(0.0)
        .clip_rounded(t.r_row);
    match zoom {
        DesignZoom::Fit => container.child(image.w_full().h_full()),
        DesignZoom::Scale(factor) => container
            .key("design-preview-zoom-scroll")
            .scroll_xy()
            .child(image.size(css[0] * factor, css[1] * factor))
            .pocket_scroll_bar(k),
    }
}

pub(super) fn toolbar(s: &DesktopState, frame: &DesignFrame, k: &Kit, t: &PocketTokens) -> El {
    let mut bar = row()
        .w_full()
        .min_w(0.0)
        .gap(5.0)
        .flex_wrap()
        .items_center();
    if s.design_system_can_edit() {
        bar = bar.child(super::live::start_button(k, t));
    }
    for (mode, label) in [
        (DesignPick::Inspect, "Inspect"),
        (DesignPick::Comment, "Comment"),
        (DesignPick::Text, "Pick text"),
    ] {
        if mode != DesignPick::Inspect && !s.design_system_can_edit() {
            continue;
        }
        bar = bar.child(seg_btn(
            format!("design-pick-{mode:?}"),
            label,
            s.design.render.action == mode,
            k,
            t,
            move |st| st.design.render.action = mode,
        ));
    }
    bar = bar.child(small_action_btn(
        "design-refresh-frame",
        &icons::RELOAD,
        "Reload preview",
        false,
        k,
        t,
        |st| st.design.render.refresh(),
    ));
    let mut body = col().w_full().min_w(0.0).gap(5.0).child(bar);
    let snapshot = &frame.snapshot;
    if !snapshot.errors.is_empty() || !snapshot.failed_requests.is_empty() {
        body = body.child(
            text(format!(
                "{} page errors · {} failed requests",
                snapshot.errors.len(),
                snapshot.failed_requests.len()
            ))
            .font(k.ty.small)
            .color(t.warn)
            .w_full()
            .flow(),
        );
    }
    if let Some((id, target)) = &s.design.render.selected
        && *id == frame.serial
    {
        body = body.child(
            text(format!(
                "{} · {}",
                target.selector,
                target.text.chars().take(160).collect::<String>()
            ))
            .key("design-selected-element")
            .font(k.ty.small)
            .color(t.text)
            .w_full()
            .flow(),
        );
    }
    body
}

pub(super) fn presentation(
    s: &DesktopState,
    room: ConversationId,
    art: &DesignArtifactSummary,
    version: u32,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let spec = s.design_artifact_spec(room, art, version, DesignSlot::Canvas);
    let stage = col().w_full().min_h(0.0).min_w(0.0).grow(1.0).fill(t.well);
    if let Some(live) = super::live::stage(s, &spec, k, t) {
        stage.child(live)
    } else if let Some(frame) = s.design.render.frame(&spec) {
        stage.child(
            el().w_full()
                .h_full()
                .pixels_fit(frame.image.pixels(), SurfaceFit::Fit),
        )
    } else {
        stage.child(waiting(s, spec, k, t))
    }
}

pub(super) fn component(
    s: &DesktopState,
    room: ConversationId,
    comp: &DesignComponentSpec,
    mode: Option<&str>,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let active = s
        .design
        .render
        .component
        .as_ref()
        .filter(|(slug, _)| slug == &comp.slug);
    let mut buttons = row().w_full().min_w(0.0).flex_wrap().gap(4.0);
    for state in std::iter::once(None).chain(comp.states.iter().map(Some)) {
        let key = (comp.slug.clone(), state.cloned());
        buttons = buttons.child(seg_btn(
            format!("design-component-{}-{:?}", comp.slug, state),
            state.map_or("All states", String::as_str),
            active == Some(&key),
            k,
            t,
            move |st| {
                let current = &mut st.design.render.component;
                *current = (current.as_ref() != Some(&key)).then(|| key.clone());
            },
        ));
    }
    let mut result = col().w_full().min_w(0.0).gap(4.0).child(buttons);
    if let Some((slug, state)) = active {
        let spec = s.design_component_spec(room, slug, state.as_deref(), mode);
        result = result.child(panel(s, spec, 280.0, k, t));
    }
    result
}

pub(super) fn panel(
    s: &DesktopState,
    spec: RenderSpec,
    height: f32,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let body = col().w_full().min_w(0.0).h(height).fill(t.well);
    if let Some(frame) = s.design.render.frame(&spec) {
        body.child(picture(s, &spec, frame, k, t))
    } else {
        body.child(waiting(s, spec, k, t))
    }
}
