
use pp_protocol::types::{GoalState, WatchState};
use rune::{
    El, el, row, text,
};
use rune_kit::Kit;

use crate::text_flow::TextFlow;
use crate::theme_kit::PocketTokens;

use super::super::{status_tint, truncate_chars};

pub(crate) fn render_goal_watch_bar(
    goal: Option<&GoalState>,
    watch: Option<&WatchState>,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let mut strip = row()
        .key("composer-goal-watch-bar")
        .w_full()
        .items_center()
        .flex_wrap()
        .gap(6.0);

    if let Some(g) = goal {
        let (fg, bg) = status_tint(&g.status, t);
        let mut label = format!("Goal: {}", truncate_chars(&g.command, 48));
        if !g.status.is_empty() {
            label.push_str(" · ");
            label.push_str(&g.status);
        }
        if g.max > 0 {
            label.push_str(&format!(" ({}/{})", g.tries, g.max));
        }
        strip = strip.child(
            row()
                .key("composer-goal-pill")
                .fluid()
                .items_center()
                .gap(6.0)
                .px(9.0)
                .py(4.0)
                .radius(t.r_pill)
                .fill(bg)
                .border(1.0, fg.alpha(0.3))
                .child(el().size(6.0, 6.0).radius(3.0).fill(fg))
                .child(
                    text(label)
                        .font(k.ty.small_medium.mono())
                        .color(fg)
                        .truncate(),
                ),
        );
    }

    if let Some(w) = watch {
        let (fg, bg) = status_tint(&w.status, t);
        let mut label = format!("PR #{}", w.number);
        if !w.title.trim().is_empty() {
            label.push_str(" · ");
            label.push_str(&truncate_chars(&w.title, 36));
        }
        if !w.status.is_empty() {
            label.push_str(" · ");
            label.push_str(&w.status);
        }
        strip = strip.child(
            row()
                .key("composer-watch-pill")
                .fluid()
                .items_center()
                .gap(6.0)
                .px(9.0)
                .py(4.0)
                .radius(t.r_pill)
                .fill(bg)
                .border(1.0, fg.alpha(0.3))
                .child(el().size(6.0, 6.0).radius(3.0).fill(fg))
                .child(text(label).font(k.ty.small_medium).color(fg).truncate()),
        );
    }

    strip
}

