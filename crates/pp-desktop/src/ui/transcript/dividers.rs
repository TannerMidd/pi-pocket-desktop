
use rune::{Color, Cursor, El, col, el, row, text};
use rune_kit::Kit;

use crate::app_state::DesktopState;
use crate::text_flow::TextFlow;
use crate::theme_kit::PocketTokens;
use crate::ui::icons;
use crate::ui::markdown::reply_md;


pub(super) fn render_static_divider(
    key: String,
    icon: &'static rune::Icon,
    title: &str,
    accent: Color,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let pill = row()
        .key(format!("{key}-pill"))
        .items_center()
        .gap(6.0)
        .px(11.0)
        .py(4.0)
        .radius(t.r_pill)
        .fill(t.card)
        .border(1.0, t.hair)
        .fluid()
        .child(icons::svg(icon, 12.5, accent))
        .child(text(title).font(k.ty.small_medium).color(t.muted).truncate());

    row()
        .key(key)
        .w_full()
        .items_center()
        .gap(10.0)
        .child(el().grow(1.0).h(1.0).fill(t.hair))
        .child(pill)
        .child(el().grow(1.0).h(1.0).fill(t.hair))
}

#[allow(clippy::too_many_arguments)]
pub(super) fn render_divider_card(
    s: &DesktopState,
    id: u64,
    icon: &'static rune::Icon,
    title: &str,
    summary: &str,
    accent: Color,
    pane_key: &str,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let trimmed = summary.trim();
    let single_line = !trimmed.is_empty() && !trimmed.contains('\n') && trimmed.len() <= 72;
    let has_expandable = !trimmed.is_empty() && !single_line;
    let toggle_key = format!("div-{id}");
    let expanded = has_expandable && s.app.expanded_tools.contains(&toggle_key);

    let mut pill = row()
        .key(format!("{pane_key}-div-{id}-pill"))
        .items_center()
        .gap(6.0)
        .px(11.0)
        .py(4.0)
        .radius(t.r_pill)
        .fill(t.card)
        .border(1.0, t.hair)
        .fluid()
        .child(icons::svg(icon, 12.5, accent))
        .child(text(title).font(k.ty.small_medium).color(t.muted).truncate());

    if single_line {
        pill = pill.child(text("·").font(k.ty.small).color(t.faint)).child(
            text(trimmed)
                .font(k.ty.small)
                .color(t.faint)
                .truncate(),
        );
    } else if has_expandable {
        let tk = toggle_key.clone();
        pill = pill
            .hover_fill(t.card_raised)
            .cursor(Cursor::Pointer)
            .on_press(move |st: &mut DesktopState| {
                if !st.app.expanded_tools.remove(&tk) {
                    st.app.expanded_tools.insert(tk.clone());
                }
            })
            .child(text("·").font(k.ty.small).color(t.faint))
            .child(
                row()
                    .items_center()
                    .gap(3.0)
                    .child(
                        text(if expanded { "Hide summary" } else { "Show summary" })
                            .font(k.ty.small)
                            .color(t.link),
                    )
                    .child(icons::svg(
                        if expanded {
                            &icons::CHEVRON_DOWN
                        } else {
                            &icons::CHEVRON_RIGHT
                        },
                        11.5,
                        t.link,
                    )),
            );
    }

    let line = row()
        .key(format!("{pane_key}-div-{id}-row"))
        .w_full()
        .items_center()
        .gap(10.0)
        .child(el().grow(1.0).h(1.0).fill(t.hair))
        .child(pill)
        .child(el().grow(1.0).h(1.0).fill(t.hair));

    let mut wrapper = col()
        .key(format!("{pane_key}-div-{id}"))
        .w_full()
        .min_w(0.0)
        .gap(8.0)
        .child(line);

    if expanded {
        let cleaned = trimmed.replace("<summary>", "").replace("</summary>", "");
        wrapper = wrapper.child(
            col()
                .key(format!("{pane_key}-div-{id}-summary"))
                .w_full()
                .min_w(0.0)
                .px(14.0)
                .py(12.0)
                .radius(t.r_card)
                .fill(t.card)
                .border(1.0, t.hair)
                .child(
                    reply_md(cleaned.trim(), s, s.app.active_session, k)
                        .key(format!("{pane_key}-div-{id}-md"))
                        .selectable(true)
                        .wrap_anywhere(true)
                        .windowed(cleaned.len() > 2048)
                        .build(k),
                ),
        );
    }

    wrapper
}

