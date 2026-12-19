use pp_protocol::types::PiCliSessionItem;
use pp_state::AppAction;
use rune::{
    El, ScrollSpec, Tx, col,
    el, row, text,
};
use rune_kit::{Kit, TextInput};

use crate::app_state::DesktopState;
use crate::theme_kit::{PocketScrollBar, PocketTokens};
use crate::ui::icons;
use crate::ui::sheets_settings::widgets::sheet_button;

use super::widgets::{modal_header, badge_pill, primary_icon_button};

// ---------------------------------------------------------------------------
// 6. Import Pi CLI Sessions Modal
// ---------------------------------------------------------------------------

pub fn render_pi_sessions_modal(s: &DesktopState, k: &Kit) -> El {
    let t = k.ext::<PocketTokens>();
    let subtitle = format!("{} sessions found on disk", s.app.pi_sessions.len());
    let header = modal_header(
        &icons::TERMINAL,
        "Import Pi CLI Session",
        Some(&subtitle),
        k,
        &t,
    );

    let search_input = TextInput::new(&s.pi_sessions_search_edit)
        .placeholder("Search terminal sessions by title or folder…")
        .width(None)
        .autofocus()
        .on_edit(|st: &mut DesktopState| &mut st.pi_sessions_search_edit)
        .on_submit(|st: &mut DesktopState, _tx: &mut Tx| {
            run_pi_sessions_search(st);
        })
        .build(k);

    let search_btn = sheet_button(
        row()
            .key("pi-sess-search-btn")
            .min_h(24.0)
            .px(11.0)
            .py(6.0)
            .gap(5.0)
            .items_center()
            .radius(t.r_control)
            .fill(t.brand_fill)
            .hover_fill(t.brand_fill_hover)
            .child(icons::svg(&icons::SEARCH, 13.0, t.brand_fill_ink).a11y_hidden())
            .child(text("Search").font(k.ty.small_medium).color(t.brand_fill_ink)),
        "Search",
        false,
        k,
        |st| {
            run_pi_sessions_search(st);
        },
    );

    let toolbar = row()
        .key("pi-sess-toolbar")
        .w_full()
        .px(16.0)
        .py(11.0)
        .gap(8.0)
        .items_center()
        .fill(t.card)
        .border_sides([0.0, 0.0, 1.0, 0.0], t.hair)
        .child(
            el().key("pi-sess-search-slot")
                .grow(1.0)
                .min_w(0.0)
                .child(search_input),
        )
        .child(search_btn);

    let mut list_inner = col().w_full().padding(14.0).gap(8.0);
    if s.app.pi_sessions.is_empty() {
        list_inner = list_inner.child(
            col().w_full().py(38.0).center().child(
                text("No matching Pi CLI sessions found.")
                    .font(k.ty.small)
                    .color(t.muted),
            ),
        );
    } else {
        for (idx, item) in s.app.pi_sessions.iter().enumerate() {
            list_inner = list_inner.child(render_pi_session_row(idx, item, k, &t));
        }
    }

    let scroll_list = col()
        .key("pi-sess-scroll")
        .w_full()
        .h(440.0)
        .shrink()
        .min_h(0.0)
        .scroll(ScrollSpec::default())
        .child(list_inner)
        .pocket_scroll_bar(k);

    col()
        .key("pi-sessions-modal-card")
        .w_full()
        .min_h(0.0)
        .child(header)
        .child(toolbar)
        .child(scroll_list)
}

fn run_pi_sessions_search(st: &mut DesktopState) {
    let q = st.pi_sessions_search_edit.text.trim().to_string();
    st.dispatch(AppAction::LoadPiSessions((!q.is_empty()).then_some(q)));
}

fn render_pi_session_row(idx: usize, item: &PiCliSessionItem, k: &Kit, t: &PocketTokens) -> El {
    let title = if item.title.trim().is_empty() {
        item.path
            .rsplit('/')
            .next()
            .filter(|s| !s.is_empty())
            .unwrap_or(&item.path)
    } else {
        item.title.as_str()
    };

    let path_import = item.path.clone();
    let import_btn = primary_icon_button(
        &format!("pi-sess-import-{idx}"),
        &icons::ARROW_UP_RIGHT,
        13.0,
        "Import & Continue",
        k,
        t,
        move |st| {
            st.app.active_modal = None;
            st.dispatch(AppAction::ContinuePiSession(path_import.clone()));
        },
    );

    row()
        .key(format!("pi-sess-row-{idx}"))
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
                .child(text(title).font(k.ty.ui_medium).color(t.text).truncate())
                .child(
                    row()
                        .w_full()
                        .gap(8.0)
                        .items_center()
                        .child(
                            text(&item.cwd)
                                .font(k.ty.mono)
                                .color(t.muted)
                                .grow(1.0)
                                .min_w(0.0)
                                .truncate(),
                        )
                        .child(badge_pill(
                            &format!("{} msgs", item.messages),
                            t.link,
                            t.card_raised,
                            k,
                            t,
                        )),
                ),
        )
        .child(import_btn)
}

