use pp_protocol::types::{
    HookView, RepoWatchView,
};
use pp_state::AppAction;
use rune::{
    El, ScrollSpec, Tx, col,
    el, row, text,
};
use rune_kit::{Kit, ScrollBar, TextInput};

use crate::app_state::DesktopState;
use crate::text_flow::TextFlow;
use crate::theme_kit::PocketTokens;
use crate::ui::icons;

use super::widgets::{modal_header, badge_pill, badge_pill_icon, primary_icon_button, secondary_icon_button, danger_icon_button, disabled_button};

// ---------------------------------------------------------------------------
// 5. Hooks & Repo Watches Modal
// ---------------------------------------------------------------------------

pub fn render_hooks_modal(s: &DesktopState, k: &Kit) -> El {
    let t = k.ext::<PocketTokens>();
    let hooks_resp = s.app.hooks.as_ref();
    let base_url = hooks_resp
        .and_then(|h| h.base.as_deref())
        .filter(|b| !b.is_empty());
    let header = modal_header(
        &icons::WEBHOOK,
        "Hooks & Repo Watches",
        base_url.or(Some("Webhooks and repository triggers")),
        k,
        &t,
    );

    let active_target = s.app.active_session;
    let target_desc = s
        .app
        .active_room()
        .map(|r| format!("Target session: {}", r.display_title()))
        .unwrap_or_else(|| "Open a session to create a new webhook".to_string());

    let name_input = TextInput::new(&s.hook_name_edit)
        .placeholder("Webhook name (e.g. CI failures)")
        .width(None)
        .on_edit(|st: &mut DesktopState| &mut st.hook_name_edit)
        .build(k);

    let instr_input = TextInput::new(&s.hook_instructions_edit)
        .placeholder("Instructions for Pi when triggered…")
        .width(None)
        .on_edit(|st: &mut DesktopState| &mut st.hook_instructions_edit)
        .on_submit(|st: &mut DesktopState, _tx: &mut Tx| {
            submit_new_hook(st);
        })
        .build(k);

    let create_btn = if active_target.is_some() {
        primary_icon_button(
            "hook-create-btn",
            &icons::PLUS,
            13.5,
            "Create Hook",
            k,
            &t,
            |st| {
                submit_new_hook(st);
            },
        )
    } else {
        disabled_button("hook-create-disabled", "Create Hook", k, &t)
    };

    let refresh_btn = secondary_icon_button(
        "hook-refresh-btn",
        &icons::RELOAD,
        13.5,
        "Refresh",
        k,
        &t,
        |st| {
            st.dispatch(AppAction::LoadHooks);
        },
    );

    let form = col()
        .key("hook-create-form")
        .w_full()
        .px(16.0)
        .py(12.0)
        .gap(8.0)
        .fill(t.card)
        .border_sides([0.0, 0.0, 1.0, 0.0], t.hair)
        .child(
            row()
                .w_full()
                .items_center()
                .justify_between()
                .child(text(target_desc).font(k.ty.small).color(t.muted).truncate())
                .child(refresh_btn),
        )
        .child(
            row()
                .w_full()
                .gap(8.0)
                .items_center()
                .child(el().key("hook-name-slot").w(180.0).child(name_input))
                .child(
                    el().key("hook-instr-slot")
                        .grow(1.0)
                        .min_w(0.0)
                        .child(instr_input),
                )
                .child(create_btn),
        );

    let mut list_inner = col().w_full().padding(14.0).gap(12.0);
    let hooks_list: &[HookView] = hooks_resp.map_or(&[], |h| h.hooks.as_slice());
    let watches_list: &[RepoWatchView] = hooks_resp.map_or(&[], |h| h.repo_watches.as_slice());

    // Section 1: Webhooks
    let mut hooks_sec = col().w_full().gap(6.0).child(
        text(format!("Webhooks ({})", hooks_list.len()))
            .font(k.ty.small_medium)
            .color(t.muted),
    );
    if hooks_list.is_empty() {
        hooks_sec = hooks_sec.child(
            el().w_full()
                .padding(12.0)
                .radius(t.r_row)
                .fill(t.card)
                .border(1.0, t.hair)
                .child(
                    text("No webhooks configured yet.")
                        .font(k.ty.small)
                        .color(t.faint),
                ),
        );
    } else {
        for (idx, hook) in hooks_list.iter().enumerate() {
            hooks_sec = hooks_sec.child(render_hook_row(idx, hook, base_url, k, &t));
        }
    }

    // Section 2: Repo watches
    let mut watches_sec = col().w_full().gap(6.0).child(
        text(format!("Repository Watches ({})", watches_list.len()))
            .font(k.ty.small_medium)
            .color(t.muted),
    );
    if watches_list.is_empty() {
        watches_sec = watches_sec.child(
            el().w_full()
                .padding(12.0)
                .radius(t.r_row)
                .fill(t.card)
                .border(1.0, t.hair)
                .child(
                    text("No repository watches active.")
                        .font(k.ty.small)
                        .color(t.faint),
                ),
        );
    } else {
        for (idx, watch) in watches_list.iter().enumerate() {
            watches_sec = watches_sec.child(render_repo_watch_row(idx, watch, k, &t));
        }
    }

    list_inner = list_inner.child(hooks_sec).child(watches_sec);

    let scroll_list = col()
        .key("hooks-list-scroll")
        .w_full()
        .h(420.0)
        .shrink()
        .min_h(0.0)
        .scroll(ScrollSpec::default())
        .child(list_inner)
        .scroll_bar(k);

    col()
        .key("hooks-modal-card")
        .w_full()
        .min_h(0.0)
        .child(header)
        .child(form)
        .child(scroll_list)
}

fn submit_new_hook(st: &mut DesktopState) {
    let Some(target) = st.app.active_session else {
        return;
    };
    let name = st.hook_name_edit.text.trim().to_string();
    if name.is_empty() {
        return;
    }
    let instructions = st.hook_instructions_edit.text.trim().to_string();
    st.hook_name_edit.clear();
    st.hook_instructions_edit.clear();
    st.dispatch(AppAction::CreateHook {
        target,
        name,
        instructions,
    });
}

fn render_hook_row(
    idx: usize,
    hook: &HookView,
    base_url: Option<&str>,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let endpoint = match base_url {
        Some(base) => format!("{}{}", base.trim_end_matches('/'), hook.path),
        None => hook.path.clone(),
    };
    let hid = hook.id.clone();
    let rm_btn = danger_icon_button(
        &format!("hook-rm-{idx}-{}", hook.id),
        &icons::TRASH,
        13.0,
        "Remove",
        k,
        t,
        move |st| {
            st.dispatch(AppAction::RemoveHook(hid.clone()));
        },
    );

    let mut meta = row()
        .w_full()
        .gap(6.0)
        .flex_wrap()
        .items_center()
        .child(badge_pill(
            &format!("{} calls", hook.count),
            t.muted,
            t.card_raised,
            k,
            t,
        ));
    if hook.pip {
        meta = meta.child(badge_pill("PiP", t.spark, t.card_raised, k, t));
    } else if !hook.target_title.is_empty() {
        meta = meta.child(
            row()
                .gap(4.0)
                .items_center()
                .fluid()
                .child(icons::svg(&icons::ARROW_RIGHT, 12.0, t.muted))
                .child(
                    text(&hook.target_title)
                        .font(k.ty.small)
                        .color(t.muted)
                        .truncate(),
                ),
        );
    }

    row()
        .key(format!("hook-row-{idx}-{}", hook.id))
        .w_full()
        .px(12.0)
        .py(10.0)
        .gap(10.0)
        .items_center()
        .radius(10.0)
        .fill(t.card)
        .border(1.0, t.hair_strong)
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(3.0)
                .child(
                    text(&hook.name)
                        .font(k.ty.ui_medium)
                        .color(t.text)
                        .truncate(),
                )
                .child(text(endpoint).font(k.ty.mono).color(t.link).truncate())
                .child(meta),
        )
        .child(rm_btn)
}

fn render_repo_watch_row(idx: usize, watch: &RepoWatchView, k: &Kit, t: &PocketTokens) -> El {
    let wid = watch.id.clone();
    let rm_btn = danger_icon_button(
        &format!("watch-rm-{idx}-{}", watch.id),
        &icons::TRASH,
        13.0,
        "Remove",
        k,
        t,
        move |st| {
            st.dispatch(AppAction::RemoveRepoWatch(wid.clone()));
        },
    );

    let mut chips = row().w_full().gap(5.0).flex_wrap().items_center();
    if !watch.branch.is_empty() {
        chips = chips.child(badge_pill_icon(
            &icons::BRANCH,
            11.5,
            &watch.branch,
            t.link,
            t.card_raised,
            k,
            t,
        ));
    }
    for ev in &watch.events {
        chips = chips.child(badge_pill(ev, t.brand, t.brand_soft, k, t));
    }
    chips = chips.child(badge_pill(
        &format!("{} runs", watch.count),
        t.muted,
        t.card_raised,
        k,
        t,
    ));
    if watch.errors > 0 {
        chips = chips.child(badge_pill(
            &format!("{} err", watch.errors),
            t.err,
            t.err_soft,
            k,
            t,
        ));
    }

    row()
        .key(format!("watch-row-{idx}-{}", watch.id))
        .w_full()
        .px(12.0)
        .py(10.0)
        .gap(10.0)
        .items_center()
        .radius(10.0)
        .fill(t.card)
        .border(1.0, t.hair_strong)
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(4.0)
                .child(
                    text(&watch.repo)
                        .font(k.ty.ui_medium)
                        .color(t.text)
                        .truncate(),
                )
                .child(chips),
        )
        .child(rm_btn)
}

