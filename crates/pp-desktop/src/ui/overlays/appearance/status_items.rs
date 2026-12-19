use rune::{El, Icon, col, el, row, text};
use rune_kit::Kit;

use crate::app_state::DesktopState;
use crate::text_flow::TextFlow;
use crate::theme_kit::PocketTokens;
use crate::ui::icons;
use crate::ui::sheets_settings::widgets::{sheet_button, sheet_toggle};
use crate::ui::status_line::{
    ArrangedSlot, Slot, arranged_slots, has_custom_status_layout, move_status_slot,
    reset_status_slots, set_status_slot_shown,
};

/// Lucide `chevron-up` vector glyph matching `icons::CHEVRON_DOWN`.
static CHEVRON_UP: Icon = Icon {
    name: "chevron-up",
    view: 24.0,
    body: r#"<path d="M18 15l-6-6-6 6" fill="none" stroke="currentColor" stroke-width="1.85" stroke-linecap="round" stroke-linejoin="round"/>"#,
};

/// Renders the "Status line items" section in Appearance (`web/sheets/appearance.js:566`, P-116).
///
/// Items stay grouped by left and right clusters and reorder within their cluster. Fixed items
/// (`Connection` and `Lancet Guard`) are listed as always shown with no hide switch or move arrows.
/// "Reset" appears only after a customization has been made.
pub(super) fn render_status_items_section(
    s: &DesktopState,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let entries: Vec<ArrangedSlot> = arranged_slots(&s.app.status_order, &s.app.status_hidden)
        .into_iter()
        .filter(|entry| entry.slot.show_in_settings())
        .collect();

    let left_entries: Vec<ArrangedSlot> = entries
        .iter()
        .copied()
        .filter(|entry| entry.slot.is_left())
        .collect();
    let right_entries: Vec<ArrangedSlot> = entries
        .iter()
        .copied()
        .filter(|entry| !entry.slot.is_left())
        .collect();

    let changed = has_custom_status_layout(&s.app.status_order, &s.app.status_hidden);
    let mut header = row()
        .key("appearance-status-header")
        .w_full()
        .min_w(0.0)
        .items_center()
        .justify_between()
        .gap(8.0)
        .child(
            text("STATUS LINE ITEMS")
                .key("appearance-status-heading")
                .font(k.ty.small_medium)
                .color(t.faint),
        );

    if changed {
        let reset_body = row()
            .key("appearance-status-reset")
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
            "Reset",
            false,
            k,
            |st: &mut DesktopState| {
                reset_status_slots(&mut st.app.status_order, &mut st.app.status_hidden);
                st.save_prefs();
            },
        ));
    }

    col()
        .key("appearance-status-section")
        .w_full()
        .min_w(0.0)
        .gap(10.0)
        .pt(4.0)
        .border_sides([1.0, 0.0, 0.0, 0.0], t.hair)
        .child(header)
        .child(render_cluster_group(
            "appearance-status-left",
            "Left side",
            &left_entries,
            k,
            t,
        ))
        .child(render_cluster_group(
            "appearance-status-right",
            "Right side",
            &right_entries,
            k,
            t,
        ))
}

fn render_cluster_group(
    key: &'static str,
    title: &'static str,
    entries: &[ArrangedSlot],
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let movable: Vec<Slot> = entries
        .iter()
        .filter(|entry| !entry.slot.is_fixed())
        .map(|entry| entry.slot)
        .collect();

    let mut list = col().w_full().min_w(0.0).gap(6.0);
    for &entry in entries {
        let movable_pos = movable.iter().position(|&s| s == entry.slot);
        list = list.child(render_slot_row(entry, movable_pos, movable.len(), k, t));
    }

    col()
        .key(key)
        .w_full()
        .min_w(0.0)
        .gap(6.0)
        .child(text(title).font(k.ty.small).color(t.muted).flow())
        .child(list)
}

fn render_slot_row(
    entry: ArrangedSlot,
    movable_pos: Option<usize>,
    movable_len: usize,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let slot = entry.slot;
    let slug = slot.key_slug();
    let label = slot.label();

    let mut text_col = col()
        .grow(1.0)
        .min_w(0.0)
        .gap(1.0)
        .child(text(label).font(k.ty.ui_medium).color(t.text).flow());
    if let Some(note) = slot.note() {
        text_col = text_col.child(text(note).font(k.ty.small).color(t.muted).flow());
    }

    let mut line = row()
        .key(format!("appearance-status-row-{slug}"))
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

        let up_btn = move_arrow_button(
            format!("appearance-status-up-{slug}"),
            format!("Move {label} up"),
            &CHEVRON_UP,
            up_disabled,
            k,
            t,
            move |st: &mut DesktopState| {
                move_status_slot(&mut st.app.status_order, slot, -1);
                st.save_prefs();
            },
        );
        let down_btn = move_arrow_button(
            format!("appearance-status-down-{slug}"),
            format!("Move {label} down"),
            &icons::CHEVRON_DOWN,
            down_disabled,
            k,
            t,
            move |st: &mut DesktopState| {
                move_status_slot(&mut st.app.status_order, slot, 1);
                st.save_prefs();
            },
        );
        let switch = status_switch(
            format!("appearance-status-toggle-{slug}"),
            format!("{label} in the status line"),
            shown,
            k,
            t,
            move |st: &mut DesktopState| {
                set_status_slot_shown(&mut st.app.status_hidden, slot, !shown);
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

fn status_switch(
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
        .child(
            el().size(14.0, 14.0)
                .radius(t.r_pill)
                .fill(if on { t.brand_fill_ink } else { t.muted }),
        );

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
