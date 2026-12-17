
use pp_state::{
    AppAction, InspectorTab, PeopleTab, RoomState,
};
use rune::{Color, Cursor, El, Tx, el, row, text};
use rune_kit::Kit;

use crate::app_state::{DesktopState, Overlay};
use crate::theme_kit::PocketTokens;
use crate::ui::icons;

use super::super::util::{format_clock_hm, truncate_chars};
use super::reactions::append_reaction_controls;

#[allow(clippy::too_many_arguments)]
pub(super) fn render_answer_actions(
    s: &DesktopState,
    room: &RoomState,
    entry_id: u64,
    model: Option<&str>,
    at: Option<u64>,
    full_markdown: String,
    quote_source: String,
    has_ask_someone: bool,
    pane_key: &str,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let conv_id = room.header.id;
    let is_pinned = room.is_pinned_entry(entry_id);
    let my_uid = s.app.user.id.as_str();
    let rx_picker_key = format!("rxpick:{conv_id}:{entry_id}");
    let rx_picker_open = s.app.expanded_tools.contains(&rx_picker_key);

    let mut bar = row()
        .key(format!("{pane_key}-act-{entry_id}"))
        .w_full()
        .min_w(0.0)
        .items_center()
        .gap(5.0)
        .pt(3.0)
        .flex_wrap();

    // Timestamp (HH:MM)
    if let Some(ts) = at {
        bar = bar
            .child(
                text(format_clock_hm(ts))
                    .key(format!("{pane_key}-act-{entry_id}-ts"))
                    .font(k.ty.small)
                    .color(t.faint),
            )
            .child(el().w(1.0).h(12.0).mx(3.0).fill(t.hair));
    }

    bar = append_reaction_controls(
        bar, s, room, conv_id, entry_id, my_uid, &rx_picker_key, rx_picker_open, pane_key, k, t,
    );

    // Discuss button: quotes reply into People side-chat & opens People inspector
    let discuss_quote = if quote_source.is_empty() {
        format!("Entry #{entry_id}")
    } else {
        quote_source.clone()
    };
    bar = bar.child(
        action_icon_btn(
            format!("{pane_key}-act-{entry_id}-discuss"),
            "Discuss in People side chat",
            &icons::CHAT,
            t.muted,
            Color::TRANSPARENT,
            k,
            t,
        )
        .on_press(move |state: &mut DesktopState| {
            state.app.quoted_entry = Some((entry_id, discuss_quote.clone()));
            state.app.people_tab = PeopleTab::Chat;
            if state.app.inspector != InspectorTab::People {
                state.open_inspector(InspectorTab::People);
            }
        }),
    );

    // Pin button
    let pin_btn = if is_pinned {
        action_chip_icon(
            format!("{pane_key}-act-{entry_id}-pin"),
            "Unpin message",
            &icons::PIN,
            "Pinned",
            t.brand,
            t.brand_soft,
            k,
            t,
        )
    } else {
        action_icon_btn(
            format!("{pane_key}-act-{entry_id}-pin"),
            "Pin message",
            &icons::PIN,
            t.muted,
            Color::TRANSPARENT,
            k,
            t,
        )
    };
    bar = bar.child(pin_btn.on_press(move |state: &mut DesktopState| {
        state.dispatch(AppAction::TogglePin {
            id: conv_id,
            entry_id,
        });
    }));

    bar = bar.child(el().w(1.0).h(12.0).mx(3.0).fill(t.hair));

    // Copy button: copies FULL untruncated markdown (`full_entry_markdown`)!
    if !full_markdown.is_empty() {
        let copy_payload = full_markdown.clone();
        bar = bar.child(
            action_chip_icon(
                format!("{pane_key}-act-{entry_id}-copy"),
                "Copy reply as Markdown",
                &icons::COPY,
                "Copy",
                t.muted,
                Color::TRANSPARENT,
                k,
                t,
            )
            .on_press(move |state: &mut DesktopState, tx: &mut Tx| {
                tx.copy(copy_payload.clone());
                state.app.push_notice("info", "Copied reply");
            }),
        );
    }

    // Ask someone button (when ask-someone / pocket-ask-someone extension is enabled)
    if has_ask_someone && !full_markdown.is_empty() {
        let first_80 = truncate_chars(
            &full_markdown
                .lines()
                .map(str::trim)
                .filter(|l| !l.is_empty())
                .collect::<Vec<_>>()
                .join(" "),
            80,
        );
        let prompt = format!(
            "Use ask_someone to write a question for someone who has not seen this chat, about your answer that starts \"{first_80}\". Give them the background they need to answer."
        );
        bar = bar.child(
            action_chip_icon(
                format!("{pane_key}-act-{entry_id}-ask-someone"),
                "Draft an Ask Someone question about this reply",
                &icons::HELP,
                "Ask someone",
                t.muted,
                Color::TRANSPARENT,
                k,
                t,
            )
            .on_press(move |state: &mut DesktopState| {
                state.composer_edit.replace_text(&prompt);
                state.app.set_active_draft(prompt.clone());
                state
                    .app
                    .push_notice("info", "Drafted ask_someone prompt in composer");
            }),
        );
    }

    // More button -> opens Overlay::MessageActions { entry_id }
    bar = bar.child(
        action_chip_icon(
            format!("{pane_key}-act-{entry_id}-more"),
            "More message actions",
            &icons::MORE,
            "More",
            t.muted,
            Color::TRANSPARENT,
            k,
            t,
        )
        .on_press(move |state: &mut DesktopState| {
            state.open_overlay(Overlay::MessageActions { entry_id });
        }),
    );

    if let Some(m) = model.filter(|m| !m.trim().is_empty()) {
        bar = bar.child(el().grow(1.0)).child(
            text(m)
                .key(format!("{pane_key}-act-{entry_id}-model"))
                .font(k.ty.small)
                .color(t.faint)
                .truncate(),
        );
    }

    bar
}

pub(super) fn action_icon_btn(
    key: String,
    tooltip: &'static str,
    glyph: &'static rune::Icon,
    fg: Color,
    bg: Color,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    row()
        .key(key)
        .role("button")
        .label(tooltip)
        .help(tooltip)
        .h(24.0)
        .px(6.0)
        .center()
        .radius(6.0)
        .fill(bg)
        .hover_fill(t.card_raised)
        .press_fill(k.c.pressed)
        .cursor(Cursor::Pointer)
        .hit()
        .child(icons::svg(glyph, 13.5, fg))
}

#[allow(clippy::too_many_arguments)]
fn action_chip_icon(
    key: String,
    tooltip: &'static str,
    glyph: &'static rune::Icon,
    label: &str,
    fg: Color,
    bg: Color,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    row()
        .key(key)
        .role("button")
        .label(tooltip)
        .help(tooltip)
        .h(24.0)
        .px(6.0)
        .items_center()
        .gap(4.5)
        .radius(6.0)
        .fill(bg)
        .hover_fill(t.card_raised)
        .press_fill(k.c.pressed)
        .cursor(Cursor::Pointer)
        .hit()
        .child(icons::svg(glyph, 13.5, fg))
        .child(text(label).font(k.ty.small_medium).color(fg))
}

