
use pp_protocol::types::ConversationId;
use pp_state::{
    AppAction, RoomState,
};
use rune::{Color, El, row, text};
use rune_kit::Kit;

use crate::app_state::DesktopState;
use crate::theme_kit::PocketTokens;
use crate::ui::icons;
use crate::ui::sheets_settings::widgets::{sheet_button, sheet_toggle};

use super::actions::action_icon_btn;

/// The reactions the picker offers: every reaction the server lists (`web/transcript-entries.js`).
pub(super) fn reaction_choices(server_reactions: &[String]) -> Vec<String> {
    if server_reactions.is_empty() {
        vec![
            "👍".into(),
            "❤️".into(),
            "🔥".into(),
            "👀".into(),
            "🎉".into(),
        ]
    } else {
        server_reactions.to_vec()
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn append_reaction_pills(
    mut bar: El,
    room: &RoomState,
    conv_id: ConversationId,
    entry_id: u64,
    my_uid: &str,
    pane_key: &str,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    // Existing reaction pills (sorted deterministically)
    let entry_key = entry_id.to_string();
    if let Some(by_emoji) = room.reactions.get(&entry_key) {
        let mut pairs: Vec<(&String, &Vec<String>)> = by_emoji
            .iter()
            .filter(|(_, users)| !users.is_empty())
            .collect();
        pairs.sort_by_key(|(a, _)| *a);

        for (r_idx, (emoji, users)) in pairs.into_iter().enumerate() {
            let mine = !my_uid.is_empty() && users.iter().any(|u| u == my_uid);
            let emoji_owned = emoji.clone();
            let rx_label = format!("{emoji} {}", users.len());
            bar = bar.child(sheet_toggle(
                row()
                    .key(format!("{pane_key}-act-{entry_id}-rx-{r_idx}"))
                    .min_h(24.0)
                    .min_w(24.0)
                    .items_center()
                    .gap(4.0)
                    .px(7.0)
                    .py(2.0)
                    .radius(t.r_pill)
                    .fill(if mine { t.brand_soft } else { t.card })
                    .hover_fill(k.c.hover)
                    .border(1.0, if mine { t.brand } else { t.hair })
                    .child(text(emoji.as_str()).font(k.ty.small).color(t.text))
                    .child(
                        text(users.len().to_string())
                            .font(k.ty.small_medium)
                            .color(if mine { t.brand } else { t.muted }),
                    ),
                rx_label,
                None,
                mine,
                k,
                move |state: &mut DesktopState| {
                    state.dispatch(AppAction::ToggleReaction {
                        id: conv_id,
                        entry_id,
                        emoji: emoji_owned.clone(),
                    });
                },
            ));
        }
    }

    bar
}

#[allow(clippy::too_many_arguments)]
pub(super) fn append_reaction_controls(
    mut bar: El,
    s: &DesktopState,
    conv_id: ConversationId,
    entry_id: u64,
    rx_picker_key: &str,
    rx_picker_open: bool,
    pane_key: &str,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    // Reaction picker toggle
    let rx_toggle_key = rx_picker_key.to_string();
    bar = bar.child(
        action_icon_btn(
            format!("{pane_key}-act-{entry_id}-react"),
            "Add reaction",
            &icons::SMILE,
            if rx_picker_open { t.brand } else { t.muted },
            if rx_picker_open { t.brand_soft } else { Color::TRANSPARENT },
            k,
            t,
        )
        .expanded(rx_picker_open)
        .on_press(move |state: &mut DesktopState| {
            if !state.app.expanded_tools.remove(&rx_toggle_key) {
                state.app.expanded_tools.insert(rx_toggle_key.clone());
            }
        }),
    );

    // Inline quick reaction bar when reaction picker is toggled open
    if rx_picker_open {
        let defaults = reaction_choices(&s.app.server_meta.reactions);
        let mut picker_row = row()
            .key(format!("{pane_key}-act-{entry_id}-rxbar"))
            .flex_wrap()
            .shrink()
            .min_w(0.0)
            .items_center()
            .gap(2.0)
            .px(4.0)
            .py(2.0)
            .radius(t.r_pill)
            .fill(t.card)
            .border(1.0, t.hair_strong);
        for (p_idx, emoji) in defaults.into_iter().enumerate() {
            let emoji_owned = emoji.clone();
            let close_key = rx_picker_key.to_string();
            let opt_label = format!("{emoji} reaction");
            picker_row = picker_row.child(sheet_button(
                row()
                    .key(format!("{pane_key}-act-{entry_id}-rxopt-{p_idx}"))
                    .min_h(24.0)
                    .min_w(24.0)
                    .center()
                    .px(5.0)
                    .py(1.0)
                    .radius(t.r_pill)
                    .hover_fill(k.c.hover)
                    .child(text(emoji).font(k.ty.small).color(t.text)),
                opt_label,
                false,
                k,
                move |state: &mut DesktopState| {
                    state.app.expanded_tools.remove(&close_key);
                    state.dispatch(AppAction::ToggleReaction {
                        id: conv_id,
                        entry_id,
                        emoji: emoji_owned.clone(),
                    });
                },
            ));
        }
        bar = bar.child(picker_row);
    }

    bar
}

#[cfg(test)]
mod tests {
    use super::reaction_choices;

    #[test]
    fn p074_picker_shows_every_server_reaction() {
        let server: Vec<String> = ["👍", "❤️", "🔥", "👀", "🎉", "🚀", "✅", "🙏"]
            .into_iter()
            .map(String::from)
            .collect();
        assert_eq!(reaction_choices(&server), server);
    }

    #[test]
    fn p074_picker_keeps_defaults_when_server_lists_none() {
        let defaults = reaction_choices(&[]);
        assert_eq!(defaults.len(), 5);
        assert_eq!(defaults[0], "👍");
    }
}
