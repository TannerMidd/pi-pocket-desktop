use pp_state::{AppAction, format_token_count, parse_token_count};
use rune::{El, Tx, col, el, row, text};
use rune_kit::{Kit, TextInput};

use crate::app_state::DesktopState;
use crate::theme_kit::PocketTokens;

use super::widgets::{badge_pill, primary_btn, secondary_btn};

// ---------------------------------------------------------------------------
// Shared Auto-Compact Per-Model Editor
// ---------------------------------------------------------------------------

pub(super) fn render_active_model_auto_compact_box(
    key_prefix: &str,
    model_key: Option<&str>,
    s: &DesktopState,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let mut box_col = col()
        .w_full()
        .min_w(0.0)
        .padding(16.0)
        .gap(12.0)
        .radius(t.r_card)
        .fill(t.card)
        .border(1.0, t.hair_strong);

    let Some(model_key) = model_key else {
        return box_col
            .child(
                text("Per-Model Auto-Compact")
                    .font(k.ty.small_medium)
                    .color(t.muted),
            )
            .child(
                col().w_full().min_w(0.0).child(
                    text("Open a session with an active model to set its custom auto-compact threshold.")
                        .font(k.ty.small)
                        .color(t.faint)
                        .wrap(),
                ),
            );
    };

    let custom_tokens = s
        .app
        .server_meta
        .model_auto_compact_at
        .get(model_key)
        .copied();
    let status_badge = match custom_tokens {
        Some(tokens) => badge_pill(
            &format!("Auto-compacts at {}", format_token_count(tokens)),
            t.brand,
            t.brand_soft,
            k,
            t,
        ),
        None => badge_pill("Model default", t.muted, t.well, k, t),
    };

    let model_for_submit = model_key.to_string();
    let model_for_save = model_key.to_string();
    let model_for_reset = model_key.to_string();

    let input_el = TextInput::new(&s.auto_compact_edit)
        .placeholder("e.g. 400k")
        .width(None)
        .on_edit(|st: &mut DesktopState| &mut st.auto_compact_edit)
        .on_submit(move |st: &mut DesktopState, _tx: &mut Tx| {
            save_model_auto_compact(st, &model_for_submit);
        })
        .build(k);

    box_col = box_col
        .child(
            row()
                .w_full()
                .items_center()
                .justify_between()
                .gap(8.0)
                .flex_wrap()
                .child(
                    col()
                        .grow(1.0)
                        .min_w(0.0)
                        .gap(2.0)
                        .child(
                            text("Per-Model Auto-Compact")
                                .font(k.ty.small_medium)
                                .color(t.muted),
                        )
                        .child(text(model_key).font(k.ty.mono).color(t.text).truncate()),
                )
                .child(status_badge),
        )
        .child(
            row()
                .w_full()
                .gap(8.0)
                .items_center()
                .child(
                    el().key(format!("{key_prefix}-input-wrap"))
                        .grow(1.0)
                        .min_w(0.0)
                        .child(input_el),
                )
                .child(primary_btn(
                    format!("{key_prefix}-save"),
                    "Save",
                    k,
                    t,
                    move |st: &mut DesktopState| {
                        save_model_auto_compact(st, &model_for_save);
                    },
                ))
                .child(secondary_btn(
                    format!("{key_prefix}-reset"),
                    "Reset",
                    k,
                    t,
                    move |st: &mut DesktopState| {
                        st.app
                            .server_meta
                            .model_auto_compact_at
                            .remove(&model_for_reset);
                        st.auto_compact_edit.clear();
                        st.dispatch(AppAction::SetModelAutoCompact {
                            model: model_for_reset.clone(),
                            tokens: None,
                        });
                    },
                )),
        );

    box_col
}

fn save_model_auto_compact(st: &mut DesktopState, model_key: &str) {
    let raw = st.auto_compact_edit.text.trim().to_string();
    if raw.is_empty() {
        st.app.push_notice(
            "warning",
            "Enter a token count (e.g. 400k or 1.5m), or click Reset",
        );
        return;
    }
    let Some(tokens) = parse_token_count(&raw) else {
        st.app.push_notice(
            "warning",
            format!("Invalid token count \"{raw}\" — try values like 400k or 1.5m"),
        );
        return;
    };

    st.app
        .server_meta
        .model_auto_compact_at
        .insert(model_key.to_string(), tokens);
    st.auto_compact_edit
        .replace_text(format_token_count(tokens));
    st.dispatch(AppAction::SetModelAutoCompact {
        model: model_key.to_string(),
        tokens: Some(tokens),
    });
}

