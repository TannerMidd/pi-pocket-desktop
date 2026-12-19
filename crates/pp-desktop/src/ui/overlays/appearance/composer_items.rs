use rune::{El, Icon, col, el, row, text};
use rune_kit::Kit;

use crate::app_state::DesktopState;
use crate::ext_ui::slots::{
    ArrangedComposerItem, arranged_composer_slot, composer_slot_key_slug, extension_composer_items,
    has_custom_composer_layout, move_composer_slot, reset_composer_slots, set_composer_slot_shown,
};
use crate::text_flow::TextFlow;
use crate::theme_kit::PocketTokens;
use crate::ui::icons;
use crate::ui::sheets_settings::widgets::{sheet_button, sheet_toggle};

/// Lucide `chevron-up` vector glyph matching `icons::CHEVRON_DOWN` and `status_items.rs`.
static CHEVRON_UP: Icon = Icon {
    name: "chevron-up",
    view: 24.0,
    body: r#"<path d="M18 15l-6-6-6 6" fill="none" stroke="currentColor" stroke-width="1.85" stroke-linecap="round" stroke-linejoin="round"/>"#,
};

/// Renders the "Message box buttons" section in Appearance (`web/sheets/appearance.js` `SlotLayout`
/// for `SLOTS.composer`, P-147), mirroring `status_items.rs`.
///
/// Fixed items (`Model`) stay in their place and cannot be hidden. Movable items (`Attach files`,
/// `Plan`, `Prompt history`, `Compact context`, and any native extension buttons) can be reordered
/// and shown/hidden. "Reset" appears only after a customization has been made.
pub(super) fn render_composer_items_section(s: &DesktopState, k: &Kit, t: &PocketTokens) -> El {
    let entries: Vec<ArrangedComposerItem> = arranged_composer_slot(
        &s.app.composer_order,
        &s.app.composer_hidden,
        extension_composer_items(s),
    );
    let movable: Vec<String> = entries
        .iter()
        .filter(|entry| !entry.item.fixed)
        .map(|entry| entry.item.id.clone())
        .collect();

    let changed = has_custom_composer_layout(&s.app.composer_order, &s.app.composer_hidden);
    let mut header = row()
        .key("appearance-composer-header")
        .w_full()
        .min_w(0.0)
        .items_center()
        .justify_between()
        .gap(8.0)
        .child(
            text("MESSAGE BOX BUTTONS")
                .key("appearance-composer-heading")
                .font(k.ty.small_medium)
                .color(t.faint),
        );

    if changed {
        let reset_body = row()
            .key("appearance-composer-reset")
            .min_w(24.0)
            .min_h(26.0)
            .px(10.0)
            .py(4.0)
            .items_center()
            .justify_center()
            .radius(t.r_control)
            .fill(t.card)
            .border(1.0, t.hair_strong)
            .hover_fill(k.c.hover)
            .child(text("Reset").font(k.ty.small_medium).color(t.text));
        header = header.child(sheet_button(
            reset_body,
            "Reset message box buttons",
            false,
            k,
            |st: &mut DesktopState| {
                reset_composer_slots(&mut st.app.composer_order, &mut st.app.composer_hidden);
                st.save_prefs();
            },
        ));
    }

    let mut list = col().w_full().min_w(0.0).gap(6.0);
    for entry in &entries {
        let movable_pos = movable.iter().position(|id| id == &entry.item.id);
        list = list.child(render_composer_row(entry, movable_pos, movable.len(), k, t));
    }

    col()
        .key("appearance-composer-section")
        .w_full()
        .min_w(0.0)
        .gap(10.0)
        .pt(4.0)
        .border_sides([1.0, 0.0, 0.0, 0.0], t.hair)
        .child(header)
        .child(list)
}

fn render_composer_row(
    entry: &ArrangedComposerItem,
    movable_pos: Option<usize>,
    movable_len: usize,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let id = entry.item.id.clone();
    let slug = composer_slot_key_slug(&id);
    let label = entry.item.label.clone();
    let note = if entry.item.fixed {
        Some("Always shown".to_string())
    } else {
        entry
            .item
            .ext_button
            .as_ref()
            .filter(|ext| !ext.module.trim().is_empty())
            .map(|ext| format!("From {}", ext.module))
    };

    let mut text_col = col().grow(1.0).min_w(0.0).gap(1.0).child(
        text(label.clone())
            .font(k.ty.ui_medium)
            .color(t.text)
            .flow(),
    );
    if let Some(note) = note {
        text_col = text_col.child(text(note).font(k.ty.small).color(t.muted).flow());
    }

    let mut line = row()
        .key(format!("appearance-composer-row-{slug}"))
        .w_full()
        .min_w(0.0)
        .px(10.0)
        .py(7.0)
        .gap(10.0)
        .items_center()
        .radius(t.r_card)
        .fill(t.card)
        .border(1.0, t.hair)
        .child(text_col);

    if let Some(pos) = movable_pos {
        let up_disabled = pos == 0;
        let down_disabled = pos + 1 >= movable_len;
        let shown = !entry.hidden;
        let fixed = entry.item.fixed;

        let id_up = id.clone();
        let up_btn = move_arrow_button(
            format!("appearance-composer-up-{slug}"),
            format!("Move {label} earlier"),
            &CHEVRON_UP,
            up_disabled,
            k,
            t,
            move |st: &mut DesktopState| {
                let ext = extension_composer_items(st);
                move_composer_slot(&mut st.app.composer_order, ext, &id_up, -1);
                st.save_prefs();
            },
        );
        let id_down = id.clone();
        let down_btn = move_arrow_button(
            format!("appearance-composer-down-{slug}"),
            format!("Move {label} later"),
            &icons::CHEVRON_DOWN,
            down_disabled,
            k,
            t,
            move |st: &mut DesktopState| {
                let ext = extension_composer_items(st);
                move_composer_slot(&mut st.app.composer_order, ext, &id_down, 1);
                st.save_prefs();
            },
        );
        let id_toggle = id;
        let switch = composer_switch(
            format!("appearance-composer-toggle-{slug}"),
            format!("{label} in the message box"),
            shown,
            k,
            t,
            move |st: &mut DesktopState| {
                set_composer_slot_shown(&mut st.app.composer_hidden, &id_toggle, fixed, !shown);
                st.save_prefs();
            },
        );

        line = line.child(
            row()
                .items_center()
                .gap(4.0)
                .child(up_btn)
                .child(down_btn)
                .child(switch),
        );
    }

    line
}

fn move_arrow_button(
    key: String,
    label: String,
    icon: &'static Icon,
    disabled: bool,
    k: &Kit,
    t: &PocketTokens,
    on_press: impl Fn(&mut DesktopState) + 'static,
) -> El {
    let mut body = row()
        .key(key)
        .size(26.0, 26.0)
        .center()
        .radius(t.r_control)
        .fill(t.well)
        .border(1.0, t.hair)
        .help(label.clone())
        .child(icons::svg(icon, 13.5, t.muted).a11y_hidden());
    if !disabled {
        body = body.hover_fill(k.c.hover);
    }
    sheet_button(body, label, disabled, k, on_press)
}

fn composer_switch(
    key: String,
    label: String,
    on: bool,
    k: &Kit,
    t: &PocketTokens,
    on_toggle: impl Fn(&mut DesktopState) + 'static,
) -> El {
    let track = row()
        .w(36.0)
        .h(20.0)
        .px(2.0)
        .items_center()
        .justify_start()
        .radius(t.r_pill)
        .fill(if on { t.brand_fill } else { t.well })
        .border(1.0, if on { t.brand_fill } else { t.hair_strong })
        .child(if on { el().grow(1.0) } else { el() })
        .child(el().size(14.0, 14.0).radius(t.r_pill).fill(if on {
            t.brand_fill_ink
        } else {
            t.muted
        }));

    let hit = row()
        .key(key)
        .size(40.0, 26.0)
        .center()
        .radius(t.r_pill)
        .hover_fill(k.c.hover)
        .help(label.clone())
        .child(track.a11y_hidden());

    sheet_toggle(hit, label, None, on, k, on_toggle)
}
