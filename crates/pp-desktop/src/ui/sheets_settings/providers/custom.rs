use pp_protocol::types::CustomProviderRow;
use pp_state::AppAction;
use rune::{El, Tx, col, el, row, text};
use rune_kit::{Kit, TextInput};

use crate::app_state::DesktopState;
use crate::theme_kit::PocketTokens;
use crate::ui::icons;

use super::super::widgets::{section_card, badge_pill, badge_pill_icon, primary_icon_btn, danger_compact_icon_btn};

pub(super) fn append_custom_providers_section(
    mut scroll_inner: El,
    s: &DesktopState,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    // Custom Providers Section
    let mut custom_col = col().w_full().min_w(0.0).gap(8.0);
    if s.app.custom_providers.is_empty() {
        custom_col = custom_col.child(
            col().w_full().min_w(0.0).child(
                text("No custom OpenAI-compatible providers added yet.")
                    .font(k.ty.small)
                    .color(t.faint)
                    .wrap(),
            ),
        );
    } else {
        for cp in &s.app.custom_providers {
            custom_col = custom_col.child(render_custom_provider_row(cp, k, t));
        }
    }

    // Compact inline Add form
    let name_input = el()
        .key("custom-prov-name-wrap")
        .grow(1.0)
        .min_w(0.0)
        .child(
            TextInput::new(&s.custom_prov_name_edit)
                .placeholder("Name (e.g. Ollama)")
                .width(None)
                .on_edit(|st: &mut DesktopState| &mut st.custom_prov_name_edit)
                .build(k),
        );
    let url_input = el()
        .key("custom-prov-url-wrap")
        .grow(1.4)
        .min_w(0.0)
        .child(
            TextInput::new(&s.custom_prov_url_edit)
                .placeholder("https://api.example.com/v1")
                .width(None)
                .on_edit(|st: &mut DesktopState| &mut st.custom_prov_url_edit)
                .build(k),
        );
    let key_input = el()
        .key("custom-prov-key-wrap")
        .grow(1.0)
        .min_w(0.0)
        .child(
            TextInput::new(&s.custom_prov_key_edit)
                .secure()
                .placeholder("API key (optional)")
                .width(None)
                .on_edit(|st: &mut DesktopState| &mut st.custom_prov_key_edit)
                .on_submit(|st: &mut DesktopState, _tx: &mut Tx| {
                    submit_custom_provider(st);
                })
                .build(k),
        );

    let add_form = col()
        .w_full()
        .min_w(0.0)
        .padding(10.0)
        .gap(8.0)
        .radius(t.r_card)
        .fill(t.well)
        .border(1.0, t.hair)
        .child(
            text("Add Custom Provider")
                .font(k.ty.small_medium)
                .color(t.text),
        )
        .child(
            row()
                .w_full()
                .gap(8.0)
                .items_center()
                .child(name_input)
                .child(url_input),
        )
        .child(
            row()
                .w_full()
                .gap(8.0)
                .items_center()
                .child(key_input)
                .child(primary_icon_btn(
                    "custom-prov-add-btn",
                    &icons::PLUS,
                    13.5,
                    "Add Provider",
                    k,
                    t,
                    submit_custom_provider,
                )),
        );

    custom_col = custom_col.child(add_form);

    scroll_inner = scroll_inner.child(section_card(
        &icons::GLOBE,
        "Custom Providers",
        "Connect local or OpenAI-compatible endpoints (Ollama, vLLM, LiteLLM, etc.).",
        custom_col,
        k,
        t,
    ));

    scroll_inner
}

fn submit_custom_provider(st: &mut DesktopState) {
    let name = st.custom_prov_name_edit.text.trim().to_string();
    let base_url = st.custom_prov_url_edit.text.trim().to_string();
    let key = st.custom_prov_key_edit.text.trim().to_string();

    if name.is_empty() || base_url.is_empty() {
        st.app
            .push_notice("warning", "Enter both a provider name and base URL");
        return;
    }

    let no_key = key.is_empty();
    let api_key = (!no_key).then_some(key);

    st.dispatch(AppAction::CreateCustomProvider {
        name,
        base_url,
        api_key,
        no_key,
    });
    st.custom_prov_name_edit.clear();
    st.custom_prov_url_edit.clear();
    st.custom_prov_key_edit.clear();
}


fn render_custom_provider_row(cp: &CustomProviderRow, k: &Kit, t: &PocketTokens) -> El {
    let id_del = cp.id.clone();
    let mut meta_row = row()
        .w_full()
        .gap(6.0)
        .items_center()
        .child(text(&cp.name).font(k.ty.ui_medium).color(t.text).truncate());
    if !cp.models.is_empty() {
        meta_row = meta_row.child(badge_pill(
            &format!("{} models", cp.models.len()),
            t.muted,
            t.card,
            k,
            t,
        ));
    }
    if !cp.key.trim().is_empty() {
        meta_row = meta_row.child(badge_pill_icon(
            &icons::CHECK,
            12.0,
            "Key set",
            t.ok,
            t.ok_soft,
            k,
            t,
        ));
    }

    row()
        .key(format!("custom-prov-row-{}", cp.id))
        .w_full()
        .px(10.0)
        .py(8.0)
        .gap(10.0)
        .items_center()
        .radius(t.r_row)
        .fill(t.well)
        .border(1.0, t.hair)
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(2.0)
                .child(meta_row)
                .child(
                    text(&cp.base_url)
                        .font(k.ty.mono)
                        .color(t.muted)
                        .truncate(),
                ),
        )
        .child(danger_compact_icon_btn(
            format!("custom-prov-del-{}", cp.id),
            &icons::TRASH,
            13.0,
            "Delete",
            k,
            t,
            move |st: &mut DesktopState| {
                st.dispatch(AppAction::DeleteCustomProvider(id_del.clone()));
            },
        ))
}

