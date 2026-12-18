use pp_protocol::types::{ModelRef, ModelSummary};
use pp_state::AppAction;
use rune::{Color, Cursor, El, ScrollSpec, col, el, row, text};
use rune_kit::{Kit, ScrollBar, TextInput};

use crate::app_state::DesktopState;
use crate::theme_kit::PocketTokens;
use crate::ui::icons;
use crate::ui::sheets_settings::apply_default_model;

use super::widgets::{push_modal, badge_pill, secondary_icon_button, format_context_window};
use super::THINKING_LEVELS;

// ---------------------------------------------------------------------------
// Model Picker Modal
// ---------------------------------------------------------------------------

pub(crate) fn push_model_picker(
    overlays: &mut Vec<El>,
    s: &DesktopState,
    k: &Kit,
    t: &PocketTokens,
) {
    let active_cid = s.app.active_session;
    let room = s.app.active_room();
    let current_model = room.and_then(|r| r.agent.model.as_ref());
    let current_thinking = room
        .map(|r| r.agent.thinking_level.as_str())
        .filter(|lvl| !lvl.is_empty())
        .unwrap_or("off");
    let default_model = s.app.server_meta.default_model.as_ref();
    let is_default_model = |provider: &str, model_id: &str| {
        default_model.is_some_and(|dm| dm.provider == provider && dm.model_id == model_id)
    };
    let default_thinking = default_model
        .and_then(|dm| dm.thinking_level.as_deref())
        .filter(|lvl| !lvl.is_empty())
        .unwrap_or("off");

    let header = row()
        .w_full()
        .px(16.0)
        .py(12.0)
        .gap(10.0)
        .items_center()
        .border_sides([0.0, 0.0, 1.0, 0.0], t.hair)
        .child(
            row()
                .size(28.0, 28.0)
                .center()
                .radius(t.r_control)
                .fill(t.card)
                .border(1.0, t.hair)
                .child(icons::svg(&icons::CPU, 14.5, t.brand)),
        )
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(2.0)
                .child(
                    text("Model & Reasoning")
                        .font(k.ty.body_medium)
                        .color(t.text),
                )
                .child(
                    text(
                        room.and_then(|r| r.agent.model_name.as_deref())
                            .unwrap_or("Choose a model and thinking budget"),
                    )
                    .font(k.ty.small)
                    .color(t.muted)
                    .truncate(),
                ),
        )
        .child(secondary_icon_button(
            &icons::RELOAD,
            "Refresh models",
            k,
            t,
            |st| {
                st.dispatch(AppAction::RefreshModels);
            },
        ))
        .child(
            row()
                .key("model-picker-close")
                .size(26.0, 26.0)
                .center()
                .radius(t.r_control)
                .hover_fill(k.c.hover)
                .cursor(Cursor::Pointer)
                .hit()
                .on_press(|st: &mut DesktopState| {
                    st.app.active_modal = None;
                    st.overlay = None;
                })
                .child(icons::svg(&icons::CLOSE, 14.0, t.muted)),
        );

    let filter_input = TextInput::new(&s.model_filter_edit)
        .placeholder("Filter models or providers…")
        .width(None)
        .autofocus()
        .on_edit(|st: &mut DesktopState| &mut st.model_filter_edit)
        .build(k);

    let mut thinking_row = row().w_full().gap(5.0).flex_wrap().items_center().child(
        text("Thinking")
            .font(k.ty.small_medium)
            .color(t.muted)
            .pr(4.0),
    );
    for &lvl in THINKING_LEVELS {
        let active = current_thinking.eq_ignore_ascii_case(lvl);
        thinking_row = thinking_row.child(
            row()
                .key(format!("think-lvl-{lvl}"))
                .px(9.0)
                .py(4.0)
                .radius(t.r_pill)
                .fill(if active { t.brand_soft } else { t.card })
                .border(
                    1.0,
                    if active {
                        t.brand.alpha(0.45)
                    } else {
                        t.hair
                    },
                )
                .hover_fill(if active { t.brand_soft } else { k.c.hover })
                .cursor(Cursor::Pointer)
                .hit()
                .on_press(move |st: &mut DesktopState| {
                    if let Some(id) = active_cid {
                        st.dispatch(AppAction::Configure {
                            id,
                            model: None,
                            thinking_level: Some(lvl.to_string()),
                            cwd: None,
                        });
                    }
                })
                .child(
                    text(lvl)
                        .font(k.ty.small_medium)
                        .color(if active { t.brand } else { t.muted }),
                ),
        );
    }

    let controls = col()
        .w_full()
        .px(16.0)
        .py(10.0)
        .gap(10.0)
        .border_sides([0.0, 0.0, 1.0, 0.0], t.hair)
        .child(filter_input)
        .child(thinking_row);

    let needle = s.model_filter_edit.text.trim().to_ascii_lowercase();
    let mut providers: Vec<String> = Vec::new();
    let mut favorite_matches: Vec<&ModelSummary> = Vec::new();
    let mut filtered_models: Vec<&ModelSummary> = Vec::new();
    for m in &s.app.models {
        let matches = needle.is_empty()
            || m.name.to_ascii_lowercase().contains(&needle)
            || m.id.to_ascii_lowercase().contains(&needle)
            || m.provider.to_ascii_lowercase().contains(&needle);
        if matches {
            let fav_key = format!("{}/{}", m.provider, m.id);
            if s.app.favorite_models.contains(&fav_key) {
                favorite_matches.push(m);
            }
            if !providers.iter().any(|p| p == &m.provider) {
                providers.push(m.provider.clone());
            }
            filtered_models.push(m);
        }
    }

    const MAX_SHOWN_MODELS: usize = 60;
    let total_matched = filtered_models.len();
    let mut rendered_models = 0usize;
    let mut list_inner = col().w_full().padding(12.0).gap(12.0);
    if filtered_models.is_empty() {
        list_inner = list_inner.child(
            col().w_full().py(24.0).center().child(
                text(if s.app.models.is_empty() {
                    "No models reported by server"
                } else {
                    "No matching models"
                })
                .font(k.ty.small)
                .color(t.muted),
            ),
        );
    } else {
        // Pinned FAVORITES group at the very top
        if !favorite_matches.is_empty() {
            let mut fav_group = col().w_full().gap(4.0).child(
                row()
                    .items_center()
                    .gap(5.0)
                    .px(6.0)
                    .child(icons::svg(&icons::STAR, 12.0, t.warn))
                    .child(
                        text(format!("FAVORITES ({})", favorite_matches.len()))
                            .font(k.ty.small_medium)
                            .color(t.warn),
                    ),
            );
            for m in &favorite_matches {
                let flags = ModelRowFlags {
                    active: current_model
                        .is_some_and(|cm| cm.provider == m.provider && cm.model_id == m.id),
                    default: is_default_model(&m.provider, &m.id),
                    favorite: true,
                };
                fav_group = fav_group.child(render_model_row(
                    "fav",
                    m,
                    flags,
                    active_cid,
                    k,
                    t,
                ));
            }
            list_inner = list_inner.child(fav_group);
        }

        for provider in providers {
            if rendered_models >= MAX_SHOWN_MODELS {
                break;
            }
            let mut group = col().w_full().gap(4.0).child(
                text(provider.to_uppercase())
                    .font(k.ty.small_medium)
                    .color(t.faint)
                    .px(6.0),
            );

            for m in filtered_models.iter().filter(|m| m.provider == provider) {
                if rendered_models >= MAX_SHOWN_MODELS {
                    break;
                }
                rendered_models += 1;
                let flags = ModelRowFlags {
                    active: current_model
                        .is_some_and(|cm| cm.provider == m.provider && cm.model_id == m.id),
                    default: is_default_model(&m.provider, &m.id),
                    favorite: s
                        .app
                        .favorite_models
                        .contains(&format!("{}/{}", m.provider, m.id)),
                };
                group = group.child(render_model_row(
                    "all",
                    m,
                    flags,
                    active_cid,
                    k,
                    t,
                ));
            }
            list_inner = list_inner.child(group);
        }
        if total_matched > rendered_models {
            list_inner = list_inner.child(
                el().w_full().py(8.0).center().child(
                    text(format!(
                        "Showing {rendered_models} of {total_matched} models — type above to filter"
                    ))
                    .font(k.ty.small)
                    .color(t.faint),
                ),
            );
        }
    }

    let mut card = col()
        .w_full()
        .min_w(0.0)
        .min_h(0.0)
        .child(header)
        .child(controls)
        .child(
            col()
                .key("model-picker-scroll")
                .w_full()
                .h(380.0)
                .shrink()
                .min_h(0.0)
                .scroll(ScrollSpec::default())
                .child(list_inner)
                .scroll_bar(k),
        );

    let is_owner = s.app.user.role.eq_ignore_ascii_case("owner");
    if is_owner
        && let Some(cm) = current_model
        && s.app
            .models
            .iter()
            .any(|m| m.provider == cm.provider && m.id == cm.model_id)
    {
        let session_is_default = is_default_model(&cm.provider, &cm.model_id)
            && default_thinking.eq_ignore_ascii_case(current_thinking);

        let footer_content = if session_is_default {
            row()
                .key("model-picker-default-mark")
                .min_h(32.0)
                .items_center()
                .gap(5.0)
                .child(icons::svg(&icons::CHECK, 13.0, t.ok))
                .child(text("Default").font(k.ty.small_medium).color(t.ok))
        } else {
            let prov = cm.provider.clone();
            let model_id = cm.model_id.clone();
            let thinking = current_thinking.to_string();
            row()
                .key("model-picker-make-default")
                .role("button")
                .focusable(true)
                .press_on_return()
                .label("Make default")
                .help("New sessions start with this model and thinking level")
                .min_h(32.0)
                .px(10.0)
                .py(6.0)
                .items_center()
                .radius(t.r_control)
                .hover_fill(k.c.hover)
                .cursor(Cursor::Pointer)
                .hit()
                .on_press(move |st: &mut DesktopState| {
                    apply_default_model(st, prov.clone(), model_id.clone(), thinking.clone());
                })
                .child(text("Make default").font(k.ty.small_medium).color(t.brand))
        };

        card = card.child(
            row()
                .key("model-picker-default-footer")
                .w_full()
                .min_w(0.0)
                .px(16.0)
                .py(6.0)
                .items_center()
                .border_sides([1.0, 0.0, 0.0, 0.0], t.hair)
                .child(footer_content),
        );
    }

    push_modal(
        overlays,
        "model-picker",
        600.0,
        620.0,
        false,
        t,
        card,
        |st| {
            st.app.active_modal = None;
            st.overlay = None;
        },
    );
}

#[derive(Clone, Copy)]
struct ModelRowFlags {
    active: bool,
    default: bool,
    favorite: bool,
}

fn render_model_row(
    group_prefix: &str,
    m: &ModelSummary,
    flags: ModelRowFlags,
    active_cid: Option<pp_protocol::types::ConversationId>,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let is_active = flags.active;
    let is_default = flags.default;
    let is_fav = flags.favorite;
    let prov_cl = m.provider.clone();
    let id_cl = m.id.clone();
    let fav_key = format!("{}/{}", m.provider, m.id);
    let sub_label = if is_default {
        format!("{} · default", m.id)
    } else {
        m.id.clone()
    };

    let mut badges = row().gap(5.0).items_center();
    if m.context_window > 0 {
        badges = badges.child(badge_pill(
            &format_context_window(m.context_window),
            t.muted,
            t.card,
            k,
            t,
        ));
    }
    if m.reasoning {
        badges = badges.child(badge_pill("Reasoning", t.spark, t.card, k, t));
    }
    if m.images {
        badges = badges.child(badge_pill("Images", t.link, t.card, k, t));
    }
    if is_active {
        badges = badges.child(icons::svg(&icons::CHECK, 14.0, t.brand));
    }

    let star_btn = row()
        .key(format!("model-star-{group_prefix}-{}-{}", m.provider, m.id))
        .size(26.0, 26.0)
        .center()
        .radius(t.r_row)
        .hover_fill(k.c.hover)
        .cursor(Cursor::Pointer)
        .hit()
        .on_press(move |st: &mut DesktopState| {
            if !st.app.favorite_models.remove(&fav_key) {
                st.app.favorite_models.insert(fav_key.clone());
            }
            st.save_prefs();
        })
        .child(icons::svg(
            &icons::STAR,
            13.5,
            if is_fav { t.warn } else { t.faint },
        ));

    let select_area = row()
        .key(format!(
            "model-select-{group_prefix}-{}-{}",
            m.provider, m.id
        ))
        .grow(1.0)
        .min_w(0.0)
        .px(8.0)
        .py(7.0)
        .gap(10.0)
        .items_center()
        .radius(t.r_row)
        .hover_fill(if is_active { t.brand_soft } else { k.c.hover })
        .cursor(Cursor::Pointer)
        .hit()
        .on_press(move |st: &mut DesktopState| {
            if let Some(id) = active_cid {
                st.dispatch(AppAction::Configure {
                    id,
                    model: Some(ModelRef {
                        provider: prov_cl.clone(),
                        model_id: id_cl.clone(),
                    }),
                    thinking_level: None,
                    cwd: None,
                });
            }
            st.app.active_modal = None;
            st.overlay = None;
        })
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(1.0)
                .child(
                    text(&m.name)
                        .font(k.ty.ui_medium)
                        .color(if is_active { t.brand } else { t.text })
                        .truncate(),
                )
                .child(
                    text(sub_label)
                        .font(k.ty.mono)
                        .color(if is_default { t.muted } else { t.faint })
                        .truncate(),
                ),
        )
        .child(badges);

    row()
        .key(format!("model-row-{group_prefix}-{}-{}", m.provider, m.id))
        .w_full()
        .px(4.0)
        .py(1.0)
        .gap(4.0)
        .items_center()
        .radius(t.r_row)
        .fill(if is_active {
            t.brand_soft
        } else {
            Color::TRANSPARENT
        })
        .border(
            1.0,
            if is_active {
                t.brand.alpha(0.42)
            } else {
                Color::TRANSPARENT
            },
        )
        .child(star_btn)
        .child(select_area)
}

#[cfg(test)]
mod t55_tests {
    use pp_protocol::types::{DefaultModelSpec, ModelRef, ModelSummary};
    use pp_state::{ActiveModal, AppAction};
    use rune::{ElementInfo, Env, Runtime};
    use serde_json::json;
    use tokio::sync::mpsc;

    use crate::app_state::DesktopState;
    use crate::text_flow::check::assert_no_horizontal_overflow;
    use crate::worker::BackendCommand;

    const VIEW: (f32, f32) = (1280.0, 800.0);

    fn model_picker_state(
        role: &str,
        session_model: (&str, &str),
        session_thinking: &str,
        default_model: Option<(&str, &str, Option<&str>)>,
    ) -> (DesktopState, mpsc::UnboundedReceiver<BackendCommand>) {
        let (tx, rx) = mpsc::unbounded_channel();
        let mut st = DesktopState::new_with_demo(Some(tx), None, true);
        st.apply_scene("chat");
        st.app.demo_mode = false;
        st.app.user.role = role.to_string();
        st.app.active_modal = Some(ActiveModal::ModelPicker);
        st.app.favorite_models.clear();
        st.app.models = vec![
            ModelSummary {
                provider: "faux".into(),
                id: "faux-1".into(),
                name: "faux-1".into(),
                context_window: 128_000,
                reasoning: true,
                images: true,
                levels: vec![
                    "off".into(),
                    "minimal".into(),
                    "low".into(),
                    "medium".into(),
                    "high".into(),
                ],
                scoped: Some(true),
                sign_in: None,
            },
            ModelSummary {
                provider: "faux".into(),
                id: "faux-2".into(),
                name: "faux-2".into(),
                context_window: 128_000,
                reasoning: true,
                images: false,
                levels: vec!["off".into(), "medium".into(), "high".into()],
                scoped: Some(true),
                sign_in: None,
            },
        ];
        st.app.server_meta.default_model = default_model.map(|(p, id, tl)| DefaultModelSpec {
            provider: p.to_string(),
            model_id: id.to_string(),
            thinking_level: tl.map(str::to_string),
        });
        let cid = st.app.active_session.expect("chat scene active session");
        let room = st.app.rooms.get_mut(&cid).expect("active room");
        room.agent.model = Some(ModelRef {
            provider: session_model.0.to_string(),
            model_id: session_model.1.to_string(),
        });
        room.agent.model_name = Some(session_model.1.to_string());
        room.agent.thinking_level = session_thinking.to_string();
        (st, rx)
    }

    fn run(st: DesktopState, viewport: (f32, f32)) -> Runtime<DesktopState> {
        let mut rt = Runtime::new(st, crate::ui::render_root, viewport, Env::new(true, 1.0));
        for step in 0..4 {
            rt.frame(step as f64 * 0.5);
        }
        rt
    }

    fn settle(rt: &mut Runtime<DesktopState>, from: f64) {
        for step in 1..=4 {
            rt.frame(from + step as f64 * 0.25);
        }
    }

    fn find_by_key(rt: &Runtime<DesktopState>, key: &str) -> Option<ElementInfo> {
        rt.elements()
            .into_iter()
            .find(|e| !e.exiting && e.key.as_deref() == Some(key))
    }

    fn texts_under_key(rt: &Runtime<DesktopState>, key: &str) -> Vec<String> {
        let Some(root) = find_by_key(rt, key) else {
            return Vec::new();
        };
        let prefix = format!("{}/", root.path);
        rt.elements()
            .into_iter()
            .filter(|e| !e.exiting && (e.path == root.path || e.path.starts_with(&prefix)))
            .filter_map(|e| e.text)
            .collect()
    }

    fn drain_cmds(rx: &mut mpsc::UnboundedReceiver<BackendCommand>) -> Vec<BackendCommand> {
        let mut out = Vec::new();
        while let Ok(cmd) = rx.try_recv() {
            out.push(cmd);
        }
        out
    }

    #[test]
    fn t55_default_model_row_ends_with_default_badge() {
        let (mut st, _rx) = model_picker_state(
            "owner",
            ("faux", "faux-1"),
            "medium",
            Some(("faux", "faux-2", Some("medium"))),
        );
        st.app.favorite_models.insert("faux/faux-2".into());
        let rt = run(st, VIEW);

        let all_default_texts = texts_under_key(&rt, "model-row-all-faux-faux-2");
        assert!(
            all_default_texts.iter().any(|t| t.ends_with("· default")),
            "SE-03: default model row must have text ending with '· default', got {all_default_texts:?}"
        );

        let fav_default_texts = texts_under_key(&rt, "model-row-fav-faux-faux-2");
        assert!(
            fav_default_texts.iter().any(|t| t.ends_with("· default")),
            "SE-03: starred default model row must also end with '· default', got {fav_default_texts:?}"
        );

        let other_texts = texts_under_key(&rt, "model-row-all-faux-faux-1");
        assert!(
            !other_texts.iter().any(|t| t.ends_with("· default")),
            "SE-03: non-default model row must not show '· default', got {other_texts:?}"
        );

        assert_no_horizontal_overflow(&rt, "model-picker-panel", "SE-03 default badge layout");
    }

    #[test]
    fn t55_owner_make_default_dispatches_and_switches_to_default_mark() {
        let (st, mut rx) = model_picker_state(
            "owner",
            ("faux", "faux-1"),
            "medium",
            Some(("faux", "faux-2", Some("medium"))),
        );
        let mut rt = run(st, VIEW);

        assert!(
            find_by_key(&rt, "model-picker-default-footer").is_some(),
            "SE-03: owner must see default footer row"
        );
        let btn = find_by_key(&rt, "model-picker-make-default")
            .expect("SE-03: owner whose current model is not default must see Make default button");
        assert_eq!(
            btn.role, "button",
            "SE-03: Make default control must have button role"
        );
        assert!(
            btn.focusable,
            "SE-03: Make default button must be focusable"
        );
        assert_eq!(
            btn.help.as_deref(),
            Some("New sessions start with this model and thinking level"),
            "SE-03: Make default button must have expected tooltip"
        );
        let btn_texts = texts_under_key(&rt, "model-picker-make-default");
        assert!(
            btn_texts.iter().any(|t| t == "Make default"),
            "SE-03: Make default button text missing, got {btn_texts:?}"
        );
        for issue in rt.a11y_audit() {
            assert!(
                issue.key.as_deref() != Some("model-picker-make-default")
                    && !issue.detail.contains("\"Make default\""),
                "SE-03: Make default button must have no a11y issue, got {:?} {}",
                issue.rule,
                issue.detail
            );
        }
        assert!(
            find_by_key(&rt, "model-picker-default-mark").is_none(),
            "SE-03: Default mark must not show while session differs from default"
        );

        // Press Make default -> dispatches UpdateServerSetting defaultModel for current model+level
        rt.click("model-picker-make-default");
        settle(&mut rt, 4.0);

        let cmds = drain_cmds(&mut rx);
        assert!(
            cmds.iter().any(|c| matches!(
                c,
                BackendCommand::App(AppAction::UpdateServerSetting { key, value })
                    if key == "defaultModel"
                        && value == &json!({
                            "provider": "faux",
                            "modelId": "faux-1",
                            "thinkingLevel": "medium"
                        })
            )),
            "SE-03: pressing Make default must dispatch UpdateServerSetting defaultModel, got {cmds:?}"
        );

        assert_eq!(
            rt.state.app.server_meta.default_model.as_ref().map(|d| (
                d.provider.as_str(),
                d.model_id.as_str(),
                d.thinking_level.as_deref()
            )),
            Some(("faux", "faux-1", Some("medium"))),
            "SE-03: local server_meta.default_model must update immediately"
        );
        assert!(
            find_by_key(&rt, "model-picker-make-default").is_none(),
            "SE-03: Make default button must turn into Default mark after setting default"
        );
        let mark_texts = texts_under_key(&rt, "model-picker-default-mark");
        assert!(
            mark_texts.iter().any(|t| t == "Default"),
            "SE-03: footer must show Default mark once current model and level match default, got {mark_texts:?}"
        );
        let new_default_texts = texts_under_key(&rt, "model-row-all-faux-faux-1");
        assert!(
            new_default_texts.iter().any(|t| t.ends_with("· default")),
            "SE-03: newly defaulted model row must end with '· default', got {new_default_texts:?}"
        );

        assert_no_horizontal_overflow(&rt, "model-picker-panel", "SE-03 after Make default");
    }

    #[test]
    fn t55_owner_same_model_different_thinking_shows_make_default() {
        let (st, mut rx) = model_picker_state(
            "owner",
            ("faux", "faux-1"),
            "high",
            Some(("faux", "faux-1", Some("medium"))),
        );
        let mut rt = run(st, VIEW);

        let row_texts = texts_under_key(&rt, "model-row-all-faux-faux-1");
        assert!(
            row_texts.iter().any(|t| t.ends_with("· default")),
            "SE-03: default model row still shows '· default' even when session thinking level differs"
        );
        assert!(
            find_by_key(&rt, "model-picker-make-default").is_some(),
            "SE-03: Make default must show when thinking level differs from default"
        );

        rt.click("model-picker-make-default");
        settle(&mut rt, 4.0);
        let cmds = drain_cmds(&mut rx);
        assert!(
            cmds.iter().any(|c| matches!(
                c,
                BackendCommand::App(AppAction::UpdateServerSetting { key, value })
                    if key == "defaultModel"
                        && value == &json!({
                            "provider": "faux",
                            "modelId": "faux-1",
                            "thinkingLevel": "high"
                        })
            )),
            "SE-03: Make default must send the session's current thinking level, got {cmds:?}"
        );
        assert!(find_by_key(&rt, "model-picker-default-mark").is_some());
    }

    #[test]
    fn t55_non_owner_has_no_default_footer() {
        for role in ["member", "viewer", ""] {
            let (st, _rx) = model_picker_state(
                role,
                ("faux", "faux-1"),
                "medium",
                Some(("faux", "faux-2", Some("medium"))),
            );
            let rt = run(st, VIEW);

            let default_texts = texts_under_key(&rt, "model-row-all-faux-faux-2");
            assert!(
                default_texts.iter().any(|t| t.ends_with("· default")),
                "SE-03 ({role:?}): non-owner still sees '· default' badge on default model row"
            );
            assert!(
                find_by_key(&rt, "model-picker-default-footer").is_none(),
                "SE-03 ({role:?}): non-owner must not see default footer"
            );
            assert!(
                find_by_key(&rt, "model-picker-make-default").is_none(),
                "SE-03 ({role:?}): non-owner must not see Make default button"
            );
            assert!(
                find_by_key(&rt, "model-picker-default-mark").is_none(),
                "SE-03 ({role:?}): non-owner must not see Default mark"
            );
            assert!(
                !rt.elements()
                    .iter()
                    .any(|e| !e.exiting && e.text.as_deref() == Some("Make default")),
                "SE-03 ({role:?}): Make default text must not appear for non-owner"
            );
        }
    }

    #[test]
    fn t55_long_default_model_id_does_not_overflow() {
        let long_id = "extremely-long-enterprise-model-identifier-without-any-spaces-v99-preview";
        for viewport in [(1280.0, 800.0), (800.0, 600.0)] {
            let (mut st, _rx) = model_picker_state(
                "owner",
                ("enterprise-provider", long_id),
                "medium",
                Some(("enterprise-provider", long_id, Some("low"))),
            );
            st.app.models.push(ModelSummary {
                provider: "enterprise-provider".into(),
                id: long_id.into(),
                name: "Extremely Long Enterprise Model Name That Must Truncate Cleanly".into(),
                context_window: 1_000_000,
                reasoning: true,
                images: true,
                levels: vec!["off".into(), "low".into(), "medium".into()],
                scoped: Some(true),
                sign_in: None,
            });
            let rt = run(st, viewport);
            assert_no_horizontal_overflow(
                &rt,
                "model-picker-panel",
                &format!("SE-03 long default model at {viewport:?}"),
            );
        }
    }
}

