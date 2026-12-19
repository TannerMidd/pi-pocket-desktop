//! Native registry and prop evaluation for extension surface components (`x.<module>.<Name>`, P-113).
//!
//! Mirrors `pi-pocket/web/surfaces.js:466-501` and `web/extension-ui.js:92, 140-155`:
//! - Validates `x.<module>.<Name>` component type syntax.
//! - Ensures a renderer can only handle types under its own `<module>` prefix.
//! - Evaluates component props (every key except `type`, `bind`, `who`) against the card's
//!   `SurfaceScope`, reads the bound value from `bind`, and passes role-gating (`enabled`, `why`).
//!
//! Built-in extensions in Pi Pocket 0.36.1 register no `web.surfaceComponent` types; third-party
//! extension renderers are browser JS and fall back to the server's plain-text fallback in
//! `ui/surfaces.rs` with a card-level "Open in web app" action.

use std::collections::BTreeMap;

use pp_protocol::types::{ConversationId, SurfaceView};
use pp_state::surfaces_expr::{SurfaceScope, eval_expr, read_path};
use rune::El;
use rune_kit::Kit;
use serde_json::Value;

use crate::app_state::DesktopState;
use crate::theme_kit::PocketTokens;

/// Evaluated inputs passed to a native extension surface component renderer.
#[allow(dead_code)]
pub(crate) struct ExtSurfaceComponentCtx<'a> {
    pub state: &'a DesktopState,
    pub conv_id: ConversationId,
    pub surface: &'a SurfaceView,
    pub comp_id: &'a str,
    pub comp_type: &'a str,
    pub pane_key: &'a str,
    /// Evaluated props (all keys except `type`, `bind`, and `who`), matching `web/surfaces.js:487-490`.
    pub props: BTreeMap<String, Value>,
    /// Optional data binding path (`/path`).
    pub bind: Option<&'a str>,
    /// Current bound value from `bind`, or `Value::Null` when unbound.
    pub value: Value,
    pub enabled: bool,
    pub why: &'a str,
    pub k: &'a Kit,
    pub t: &'a PocketTokens,
}

/// Function signature for a native extension surface component renderer.
pub(crate) type ExtSurfaceRenderer = fn(&ExtSurfaceComponentCtx<'_>) -> El;

/// Registration entry for a native extension surface component.
#[derive(Clone, Copy)]
pub(crate) struct NativeSurfaceComponent {
    pub module: &'static str,
    pub comp_type: &'static str,
    pub render: ExtSurfaceRenderer,
}

/// Native extension surface components built into the desktop.
///
/// Pi Pocket 0.36.1's built-in extensions register no `web.surfaceComponent` types. Add entries
/// here when a built-in extension introduces a native surface component.
pub(crate) const NATIVE_SURFACE_COMPONENTS: &[NativeSurfaceComponent] = &[];

/// Parses a valid `x.<module>.<Name>` extension component type (`web/extension-ui.js:92`),
/// returning `(module, name)`.
pub(crate) fn parse_extension_surface_type(comp_type: &str) -> Option<(&str, &str)> {
    let rest = comp_type.strip_prefix("x.")?;
    let (module, name) = rest.split_once('.')?;
    if module.is_empty()
        || module.len() > 40
        || !module
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
    {
        return None;
    }
    let mut name_bytes = name.bytes();
    let first = name_bytes.next()?;
    if name.len() > 40
        || !first.is_ascii_alphabetic()
        || !name_bytes.all(|b| b.is_ascii_alphanumeric())
    {
        return None;
    }
    Some((module, name))
}

/// Evaluates all component props except `type`, `bind`, and `who` against `scope`
/// (`web/surfaces.js:487-490`).
pub(crate) fn eval_extension_props(
    comp: &Value,
    scope: &SurfaceScope<'_>,
) -> BTreeMap<String, Value> {
    let mut props = BTreeMap::new();
    let Some(obj) = comp.as_object() else {
        return props;
    };
    for (key, val) in obj {
        if matches!(key.as_str(), "type" | "bind" | "who") {
            continue;
        }
        props.insert(key.clone(), eval_expr(val, scope));
    }
    props
}

/// Looks up a native renderer for `comp_type`, verifying `x.<module>.<Name>` ownership.
fn find_renderer(comp_type: &str) -> Option<ExtSurfaceRenderer> {
    let (module, _name) = parse_extension_surface_type(comp_type)?;
    #[cfg(test)]
    if let Some(render) = test_surface_renderer_override(module, comp_type) {
        return Some(render);
    }
    NATIVE_SURFACE_COMPONENTS
        .iter()
        .find(|entry| entry.module == module && entry.comp_type == comp_type)
        .map(|entry| entry.render)
}

/// Returns `true` when `surface` contains at least one `x.*` component that has no native renderer.
pub(crate) fn has_unsupported_extension_component(surface: &SurfaceView) -> bool {
    surface.components.values().any(|comp| {
        comp.get("type")
            .and_then(Value::as_str)
            .is_some_and(|ty| ty.starts_with("x.") && find_renderer(ty).is_none())
    })
}

/// Attempts to render an `x.<module>.<Name>` component using a registered native renderer.
/// Returns `None` when no native renderer is registered so the caller falls back to text.
#[allow(clippy::too_many_arguments)]
pub(crate) fn try_render_extension_component(
    state: &DesktopState,
    conv_id: ConversationId,
    surface: &SurfaceView,
    scope: &SurfaceScope<'_>,
    comp_id: &str,
    comp: &Value,
    comp_type: &str,
    enabled: bool,
    why: &str,
    pane_key: &str,
    k: &Kit,
    t: &PocketTokens,
) -> Option<El> {
    let render = find_renderer(comp_type)?;
    let bind = comp.get("bind").and_then(Value::as_str);
    let value = bind
        .map(|path| read_path(path, scope))
        .unwrap_or(Value::Null);
    let props = eval_extension_props(comp, scope);
    let ctx = ExtSurfaceComponentCtx {
        state,
        conv_id,
        surface,
        comp_id,
        comp_type,
        pane_key,
        props,
        bind,
        value,
        enabled,
        why,
        k,
        t,
    };
    Some(render(&ctx))
}

#[cfg(test)]
thread_local! {
    static TEST_SURFACE_COMPONENTS: std::cell::RefCell<Vec<NativeSurfaceComponent>> =
        const { std::cell::RefCell::new(Vec::new()) };
}

#[cfg(test)]
fn test_surface_renderer_override(module: &str, comp_type: &str) -> Option<ExtSurfaceRenderer> {
    TEST_SURFACE_COMPONENTS.with(|cell| {
        cell.borrow()
            .iter()
            .find(|entry| entry.module == module && entry.comp_type == comp_type)
            .map(|entry| entry.render)
    })
}

#[cfg(test)]
pub(crate) fn with_test_surface_components<R>(
    components: Vec<NativeSurfaceComponent>,
    f: impl FnOnce() -> R,
) -> R {
    struct Guard(Vec<NativeSurfaceComponent>);
    impl Drop for Guard {
        fn drop(&mut self) {
            TEST_SURFACE_COMPONENTS.with(|cell| {
                *cell.borrow_mut() = std::mem::take(&mut self.0);
            });
        }
    }
    let prev =
        TEST_SURFACE_COMPONENTS.with(|cell| std::mem::replace(&mut *cell.borrow_mut(), components));
    let _guard = Guard(prev);
    f()
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use pp_protocol::types::{ConversationId, SurfaceView};
    use rune::{Cx, El, Env, Runtime, col, text};
    use serde_json::json;
    use tokio::sync::mpsc;

    use super::*;
    use crate::text_flow::check::assert_no_horizontal_overflow;
    use crate::ui::surfaces::render_surface_card;
    use crate::worker::BackendCommand;

    const ROOM: ConversationId = 101;
    const SID: &str = "s-ext";

    fn render_meter(ctx: &ExtSurfaceComponentCtx<'_>) -> El {
        let heading = ctx
            .props
            .get("heading")
            .and_then(Value::as_str)
            .unwrap_or("Meter");
        let val = ctx.value.as_i64().unwrap_or(0);
        col()
            .key(format!(
                "{}-surf-{}-{}-native",
                ctx.pane_key, ctx.surface.id, ctx.comp_id
            ))
            .w_full()
            .min_w(0.0)
            .child(
                text(format!("{heading}: {val}% (enabled={})", ctx.enabled))
                    .font(ctx.k.ty.ui)
                    .color(ctx.t.text),
            )
    }

    #[test]
    fn p113_parse_extension_surface_type_validates_syntax() {
        assert_eq!(
            parse_extension_surface_type("x.acme-tools.Meter2"),
            Some(("acme-tools", "Meter2"))
        );
        for invalid in [
            "Button",
            "x.",
            "x.acme.",
            "x.Acme.Meter",
            "x.acme.2Meter",
            "x.acme.Meter.Sub",
            "x.acme/bad.Meter",
        ] {
            assert_eq!(parse_extension_surface_type(invalid), None, "{invalid}");
        }
    }

    #[test]
    fn p113_native_surface_component_dispatch_and_unsupported_open_in_web() {
        let components: HashMap<String, Value> = [
            (
                "root".to_string(),
                json!({ "type": "Column", "children": ["meter", "other"] }),
            ),
            (
                "meter".to_string(),
                json!({
                    "type": "x.acme.Meter",
                    "heading": { "@path": "/title" },
                    "bind": "/pct",
                    "who": "owner"
                }),
            ),
            (
                "other".to_string(),
                json!({
                    "type": "x.third-party.Canvas",
                    "text": "Fallback canvas summary"
                }),
            ),
        ]
        .into_iter()
        .collect();

        let surface = SurfaceView {
            id: SID.into(),
            title: "Build status".into(),
            status: "open".into(),
            who: "steer".into(),
            by: String::new(),
            call_id: "c1".into(),
            rev: 1,
            pv: 1,
            root: "root".into(),
            components,
            data: json!({ "title": "Coverage", "pct": 87 }),
            computed: None,
            waiting: true,
            final_note: None,
            fallbacks: HashMap::new(),
            can: [("meter".to_string(), false), ("other".to_string(), true)]
                .into_iter()
                .collect(),
        };

        fn view(s: &DesktopState, _: &mut Cx<DesktopState>) -> El {
            let k = crate::theme_kit::build_kit_cached_for_state(s);
            let surf = &s.app.rooms[&ROOM].surfaces[SID];
            col()
                .key("test-root")
                .w_full()
                .padding(12.0)
                .child(render_surface_card(s, ROOM, surf, "t", &k))
        }

        with_test_surface_components(
            vec![NativeSurfaceComponent {
                module: "acme",
                comp_type: "x.acme.Meter",
                render: render_meter,
            }],
            || {
                let (tx, mut rx) = mpsc::unbounded_channel();
                let mut st = DesktopState::new_with_demo(Some(tx), None, true);
                st.apply_scene("chat");
                st.app.demo_mode = false;
                let room = st.app.rooms.get_mut(&ROOM).expect("room");
                room.surfaces.clear();
                room.surfaces.insert(SID.into(), surface);

                let mut rt = Runtime::new(st, view, (360.0, 900.0), Env::new(true, 1.0));
                for step in 0..3 {
                    rt.frame(step as f64 * 0.25);
                }

                assert_no_horizontal_overflow(&rt, "t-surf-", "p113-narrow-360");

                let texts: Vec<String> = rt
                    .elements()
                    .into_iter()
                    .filter(|e| !e.exiting)
                    .filter_map(|e| e.text)
                    .collect();
                assert!(
                    texts.iter().any(|t| t == "Coverage: 87% (enabled=false)"),
                    "registered native surface component must render evaluated props & bound value: {texts:?}"
                );
                assert!(
                    texts.iter().any(|t| t == "Only the owner can use this"),
                    "disabled native surface component must show role why line: {texts:?}"
                );
                assert!(
                    texts.iter().any(|t| t == "Fallback canvas summary"),
                    "unregistered extension component must still show fallback text: {texts:?}"
                );

                // Card-level footer Open in web app button is accessible & dispatches OpenInWebApp.
                let open_key = format!("t-surf-{SID}-open-web");
                let open_el = rt
                    .elements()
                    .into_iter()
                    .find(|e| !e.exiting && e.key.as_deref() == Some(open_key.as_str()))
                    .expect("card footer open-web button");
                assert_eq!(open_el.role, "button");
                assert!(open_el.focusable);
                assert!(open_el.rect[2] >= 24.0 && open_el.rect[3] >= 24.0);

                rt.click(&open_key);
                rt.frame(1.5);
                let mut saw_open = false;
                while let Ok(cmd) = rx.try_recv() {
                    saw_open |= matches!(cmd, BackendCommand::OpenInWebApp { target, .. } if target == "/s/101");
                }
                assert!(
                    saw_open,
                    "Open in web app footer button must dispatch OpenInWebApp"
                );
            },
        );
    }
}
