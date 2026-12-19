//! Composer toolbar `⋯` ("More actions") overflow button and anchored menu (`web/composer-more.js`, P-147).
//!
//! When the composer toolbar is too narrow to keep every left-side control visible alongside the
//! model chip, folded controls (`Plan`, `Prompt history`, `Compact context`, extension composer
//! buttons, and `Attach files` at very narrow widths) move into one `⋯` button instead of
//! disappearing. Items keep their slot order and expose toggle/badge state in both the trigger's
//! accessible label and the menu rows.

use std::cell::Cell;
use std::rc::Rc;

use pp_protocol::types::ConversationId;
use pp_state::AppAction;
use rune::{Align, Color, Cursor, El, HasPopup, Icon, Side, Tx, col, el, row, text};
use rune_kit::{Kit, headless};

use crate::app_state::{DesktopState, Overlay};
use crate::ext_ui::slots::{ExtComposerAction, run_ext_composer_action};
use crate::theme_kit::PocketTokens;
use crate::ui::icons;
use crate::ui::sheets_settings::widgets::{kit_focus_ring, sheet_toggle};

use super::toolbar::open_attach_file_dialog;

/// Horizontal ellipsis (`⋯`) icon matching Lucide `ellipsis` (`web/composer-more.js:183`).
static MORE_HORIZ: Icon = Icon {
    name: "more-horiz",
    view: 24.0,
    body: r#"<circle cx="12" cy="12" r="1.6" fill="currentColor"/><circle cx="19" cy="12" r="1.6" fill="currentColor"/><circle cx="5" cy="12" r="1.6" fill="currentColor"/>"#,
};

thread_local! {
    static MORE_MENU_OPEN: Cell<bool> = const { Cell::new(false) };
    static MORE_MENU_GEN: Rc<Cell<u64>> = Rc::new(Cell::new(0));
}

pub(super) fn is_more_menu_open() -> bool {
    MORE_MENU_GEN.with(rune::memo::track_generation);
    MORE_MENU_OPEN.get()
}

pub(super) fn set_more_menu_open(open: bool) {
    if MORE_MENU_OPEN.replace(open) != open {
        MORE_MENU_GEN.with(|g| g.set(g.get().wrapping_add(1)));
    }
}

/// Action performed when a folded item inside the `⋯` menu is activated.
#[derive(Clone)]
pub(super) enum ComposerMoreAction {
    Attach(ConversationId),
    TogglePlan {
        room_id: ConversationId,
        next_on: bool,
    },
    HistorySearch,
    Compact(ConversationId),
    Ext(ExtComposerAction),
}

/// One folded toolbar entry shown inside the `⋯` menu (`web/composer-more.js:25`).
#[derive(Clone)]
pub(super) struct ComposerMoreEntry {
    pub id: String,
    pub name: String,
    pub icon: &'static Icon,
    pub toggle: bool,
    pub on: bool,
    pub badge: Option<String>,
    pub action: ComposerMoreAction,
}

/// Accessible label for the `⋯` button (`web/composer-more.js:52-60`), e.g.
/// `"More actions, Plan on"` or `"More actions, Compact context 82%"`.
pub(super) fn more_button_label(entries: &[ComposerMoreEntry]) -> String {
    let mut parts = vec!["More actions".to_string()];
    for entry in entries {
        if entry.on {
            parts.push(format!("{} on", entry.name));
        }
        if let Some(badge) = entry.badge.as_deref().filter(|b| !b.is_empty()) {
            parts.push(format!("{} {badge}", entry.name));
        }
    }
    parts.join(", ")
}

/// Accessible label for one row inside the `⋯` menu (`web/composer-more.js:229-236`).
fn more_item_label(entry: &ComposerMoreEntry) -> String {
    if !entry.toggle
        && let Some(badge) = entry.badge.as_deref().filter(|b| !b.is_empty())
    {
        return format!("{}, {badge}", entry.name);
    }
    if !entry.toggle && entry.on {
        return format!("{}, on", entry.name);
    }
    entry.name.clone()
}

fn run_more_action(st: &mut DesktopState, tx: &mut Tx, action: &ComposerMoreAction) {
    set_more_menu_open(false);
    match action {
        ComposerMoreAction::Attach(room_id) => {
            open_attach_file_dialog(*room_id, st, tx);
        }
        ComposerMoreAction::TogglePlan { room_id, next_on } => {
            st.dispatch(AppAction::SetPlan {
                id: *room_id,
                on: *next_on,
            });
        }
        ComposerMoreAction::HistorySearch => {
            st.open_overlay(Overlay::HistorySearch);
        }
        ComposerMoreAction::Compact(room_id) => {
            st.dispatch(AppAction::Compact(*room_id));
        }
        ComposerMoreAction::Ext(ext_action) => {
            run_ext_composer_action(st, ext_action);
        }
    }
}

/// Renders the `⋯` overflow trigger and its anchored menu when open (`web/composer-more.js:171-251`).
pub(super) fn render_more_control(
    entries: Vec<ComposerMoreEntry>,
    btn_size: f32,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    if entries.is_empty() {
        set_more_menu_open(false);
        return el();
    }

    let open = is_more_menu_open();
    let has_news = entries
        .iter()
        .any(|entry| entry.on || entry.badge.as_deref().is_some_and(|b| !b.is_empty()));
    let a11y_label = more_button_label(&entries);

    let mut trigger_body = row()
        .key("composer-more-btn")
        .help("More actions")
        .cursor(Cursor::Pointer)
        .hit()
        .center()
        .size(btn_size, btn_size)
        .radius(8.0)
        .fill(if open {
            t.card_raised
        } else if has_news {
            t.brand_soft
        } else {
            Color::TRANSPARENT
        })
        .hover_fill(t.card_raised)
        .border(
            1.0,
            if open {
                t.hair_strong
            } else if has_news {
                t.brand.alpha(0.38)
            } else {
                Color::TRANSPARENT
            },
        )
        .child(
            icons::svg(&MORE_HORIZ, 15.0, if has_news { t.brand } else { t.muted }).a11y_hidden(),
        );

    if has_news {
        trigger_body = trigger_body.child(
            el().key("composer-more-dot")
                .size(5.0, 5.0)
                .radius(t.r_pill)
                .fill(t.brand)
                .a11y_hidden(),
        );
    }

    let trigger = headless::Button::new(kit_focus_ring(trigger_body, k))
        .label(a11y_label)
        .press_on_return(true)
        .expanded(open)
        .has_popup(HasPopup::Menu)
        .on_press(|_s: &mut DesktopState, tx: &mut Tx| {
            let next = !MORE_MENU_OPEN.get();
            set_more_menu_open(next);
            if next {
                tx.instant();
            }
        })
        .build();

    let mut wrap = row()
        .key("composer-more-wrap")
        .items_center()
        .child(trigger);

    if open {
        let mut menu = col()
            .key("composer-more-menu")
            .anchored("composer-more-btn", Side::Top, Align::Start, 6.0)
            .raise()
            .modal(true, |_: &mut DesktopState| set_more_menu_open(false))
            .role("menu")
            .label("More actions")
            .w(232.0)
            .padding(5.0)
            .gap(2.0)
            .radius(t.r_card)
            .fill(t.panel)
            .border(1.0, t.hair_strong)
            .shadow(
                8.0,
                24.0,
                Color::BLACK.alpha(if t.is_light { 0.14 } else { 0.44 }),
            );

        for entry in entries {
            let item_label = more_item_label(&entry);
            let item_key = format!("composer-more-item-{}", entry.id);
            let mut item_row = row()
                .key(item_key)
                .w_full()
                .min_h(28.0)
                .px(8.0)
                .py(5.0)
                .gap(8.0)
                .items_center()
                .radius(t.r_row)
                .hover_fill(k.c.hover)
                .child(
                    icons::svg(entry.icon, 14.0, if entry.on { t.brand } else { t.muted })
                        .a11y_hidden(),
                )
                .child(
                    text(&entry.name)
                        .font(k.ty.small_medium)
                        .color(t.text)
                        .truncate()
                        .grow(1.0)
                        .min_w(0.0)
                        .a11y_hidden(),
                );

            if entry.toggle {
                let (pill_label, pill_fg, pill_bg) = if entry.on {
                    ("On", t.brand, t.brand_soft)
                } else {
                    ("Off", t.muted, t.well)
                };
                item_row = item_row.child(
                    el().px(6.0)
                        .py(1.5)
                        .radius(t.r_pill)
                        .fill(pill_bg)
                        .a11y_hidden()
                        .child(text(pill_label).font(k.ty.small_medium).color(pill_fg)),
                );
            } else if let Some(badge) = entry.badge.as_deref().filter(|b| !b.is_empty()) {
                item_row = item_row.child(
                    el().px(6.0)
                        .py(1.5)
                        .radius(t.r_pill)
                        .fill(t.well)
                        .a11y_hidden()
                        .child(text(badge).font(k.ty.small_medium).color(t.muted)),
                );
            } else if entry.on {
                item_row = item_row.child(
                    el().px(6.0)
                        .py(1.5)
                        .radius(t.r_pill)
                        .fill(t.brand_soft)
                        .a11y_hidden()
                        .child(text("On").font(k.ty.small_medium).color(t.brand)),
                );
            }

            let action = entry.action.clone();
            let item_btn = if entry.toggle {
                sheet_toggle(
                    item_row,
                    item_label,
                    None,
                    entry.on,
                    k,
                    move |st: &mut DesktopState| {
                        set_more_menu_open(false);
                        match &action {
                            ComposerMoreAction::TogglePlan { room_id, next_on } => {
                                st.dispatch(AppAction::SetPlan {
                                    id: *room_id,
                                    on: *next_on,
                                });
                            }
                            ComposerMoreAction::Ext(ext_action) => {
                                run_ext_composer_action(st, ext_action);
                            }
                            _ => {}
                        }
                    },
                )
            } else {
                let body = kit_focus_ring(item_row.cursor(Cursor::Pointer).hit(), k);
                headless::Button::new(body)
                    .label(item_label)
                    .press_on_return(true)
                    .on_press(move |st: &mut DesktopState, tx: &mut Tx| {
                        run_more_action(st, tx, &action);
                    })
                    .build()
            };

            menu = menu.child(item_btn);
        }

        wrap = wrap.child(menu);
    }

    wrap
}
