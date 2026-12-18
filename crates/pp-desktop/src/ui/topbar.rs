use std::cell::Cell;
use std::rc::Rc;

use pp_protocol::types::{ConversationId, SessionListItem};
use pp_state::family::FamilyIndex;
use pp_state::{AppAction, InspectorTab, RoomState, folder_color_hex};
use rune::{Align, Color, Cursor, El, Icon, Side, TextStyle, Tx, col, el, row, text};
use rune_kit::Kit;

use crate::app_state::{DesktopState, Overlay, WorkspaceBoard};
use crate::text_flow::TextFlow;
use crate::theme_kit::{PocketTokens, color_u32};
use crate::ui::icons;
use crate::worker::BackendCommand;

fn cwd_basename(cwd: &str) -> &str {
    cwd.trim_end_matches('/')
        .rsplit('/')
        .next()
        .filter(|s| !s.is_empty())
        .unwrap_or(cwd)
}

fn has_extension(s: &DesktopState, slug: &str) -> bool {
    s.app.server_meta.extensions.iter().any(|e| {
        e.strip_suffix(".ts")
            .unwrap_or(e)
            .eq_ignore_ascii_case(slug)
    })
}

fn format_thousands(n: u32) -> String {
    let digits = n.to_string();
    let len = digits.len();
    if len <= 3 {
        return digits;
    }
    let mut out = String::with_capacity(len + (len - 1) / 3);
    for (idx, ch) in digits.chars().enumerate() {
        if idx > 0 && (len - idx).is_multiple_of(3) {
            out.push(',');
        }
        out.push(ch);
    }
    out
}

fn tab_status_dot(
    sess: &SessionListItem,
    folder_color: Color,
    is_unread: bool,
    t: &PocketTokens,
) -> El {
    if sess.approval.is_some() {
        el().size(7.0, 7.0).radius(t.r_pill).fill(t.warn)
    } else if sess.is_failed() || sess.has_failed_agents() || sess.limited.is_some() {
        el().size(7.0, 7.0).radius(t.r_pill).fill(t.err)
    } else if sess.busy || sess.waiting || sess.background.unwrap_or(0) > 0 {
        el().size(7.0, 7.0).radius(t.r_pill).fill(t.brand)
    } else if is_unread {
        el().size(7.0, 7.0).radius(t.r_pill).fill(folder_color)
    } else {
        el().size(7.0, 7.0)
            .radius(t.r_pill)
            .fill(Color::TRANSPARENT)
            .border(1.5, folder_color.alpha(0.65))
    }
}

/// Renders the horizontal numbered session tabs strip (`1..9`).
/// Returns an empty zero-height element when hidden or when no sessions exist.
pub fn render_session_tabs(s: &DesktopState, k: &Kit) -> El {
    if !s.app.show_session_tabs || s.app.sessions.is_empty() {
        return el().key("session-tabs-hidden");
    }

    let t = k.ext::<PocketTokens>();
    let ordered = s.app.ordered_sessions_for_shortcuts();
    if ordered.is_empty() {
        return el().key("session-tabs-empty");
    }

    let mut strip = row()
        .key("session-tabs-scroll")
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .h_full()
        .items_center()
        .gap(4.0)
        .scroll_x();

    for (idx, sess) in ordered.into_iter().take(9).enumerate() {
        let sess_id = sess.id;
        let is_active = s.app.active_session == Some(sess_id);
        let is_split = s.app.split_session == Some(sess_id);
        let folder_color = color_u32(folder_color_hex(&sess.cwd));

        let seen = s.app.seen_at.get(&sess_id).copied().unwrap_or(0);
        let is_unread = sess
            .ended_at
            .is_some_and(|e| e.max(sess.updated_at) > seen)
            || sess.chat_at.is_some_and(|c| c > seen);

        let tab_fill = if is_active {
            t.card_raised
        } else if is_split {
            t.card
        } else {
            Color::TRANSPARENT
        };

        let mut tab = row()
            .key(format!("session-tab-{sess_id}"))
            .h(26.0)
            .max_w(196.0)
            .px(8.0)
            .gap(6.0)
            .items_center()
            .radius(t.r_row)
            .fill(tab_fill)
            .border(
                1.0,
                if is_active {
                    t.hair_strong
                } else if is_split {
                    t.hair
                } else {
                    Color::TRANSPARENT
                },
            )
            .hover_fill(if is_active { t.card_raised } else { t.card })
            .cursor(Cursor::Pointer)
            .help(format!(
                "[{}] {} · {}",
                idx + 1,
                sess.display_title(),
                sess.folder_basename()
            ))
            .on_press(move |s: &mut DesktopState| {
                s.select_session(sess_id);
            })
            .child(
                el().w(3.0)
                    .h(14.0)
                    .radius(2.0)
                    .fill(if is_active {
                        folder_color
                    } else {
                        folder_color.alpha(0.65)
                    }),
            )
            .child(
                text(format!("{}", idx + 1))
                    .font(TextStyle::new(10.5, 500.0).mono().lh(14.0))
                    .color(if is_active { t.muted } else { t.faint }),
            )
            .child(tab_status_dot(sess, folder_color, is_unread, &t))
            .child(
                text(sess.display_title())
                    .font(if is_active {
                        k.ty.small_medium
                    } else {
                        k.ty.small
                    })
                    .color(if is_active { t.text } else { t.muted })
                    .truncate()
                    .shrink()
                    .min_w(0.0),
            );

        if is_split && !is_active {
            tab = tab.child(icons::svg(&icons::SPLIT, 11.5, t.link));
        }

        strip = strip.child(tab);
    }

    let new_tab_btn = el()
        .key("session-tab-new")
        .size(24.0, 24.0)
        .center()
        .radius(t.r_row)
        .fill(Color::TRANSPARENT)
        .hover_fill(t.card_raised)
        .cursor(Cursor::Pointer)
        .help("New Session")
        .on_press(|s: &mut DesktopState| {
            s.run_named_action("new-session");
        })
        .child(icons::svg(&icons::PLUS, 13.5, t.muted));

    row()
        .key("session-tabs")
        .w_full()
        .h(34.0)
        .px(10.0)
        .gap(6.0)
        .items_center()
        .fill(t.well)
        .border_sides([0.0, 0.0, 1.0, 0.0], t.hair)
        .child(strip)
        .child(new_tab_btn)
}

/// A count or mark on a top bar button: text and its colours (text, fill, border).
#[derive(Clone)]
struct Badge {
    text: String,
    fg: Color,
    bg: Color,
    border: Color,
}

/// One icon button of the top bar.
struct IconButton {
    key: String,
    glyph: &'static Icon,
    /// The accessible name. It must start with the visible text of the button, if any.
    name: String,
    tooltip: String,
    active: bool,
    badge: Option<Badge>,
    dot: Option<Color>,
}

/// Width of one line of text, estimated from its length. The factors are a little wider than
/// the real fonts, so an estimate never lets an item run past the bar.
fn text_w(s: &str, size: f32, mono: bool) -> f32 {
    s.chars().count() as f32 * size * if mono { 0.64 } else { 0.6 }
}

fn badge_w(text: &str) -> f32 {
    (9.0 + text_w(text, 9.5, true)).max(16.0)
}

impl IconButton {
    fn width(&self) -> f32 {
        if self.badge.is_none() && self.dot.is_none() {
            return ICON_BTN_W;
        }
        let mut w = 14.0 + 15.0;
        if self.dot.is_some() {
            w += 4.5 + 6.0;
        }
        if let Some(b) = &self.badge {
            w += 4.5 + badge_w(&b.text);
        }
        w.max(34.0)
    }

    fn render(self, t: &PocketTokens, on_click: impl Fn(&mut DesktopState) + 'static) -> El {
        let (fill, border, fg, hover) = if self.active {
            (
                t.brand_soft,
                t.brand.alpha(0.38),
                t.brand,
                t.brand.alpha(0.22),
            )
        } else {
            (
                Color::TRANSPARENT,
                Color::TRANSPARENT,
                t.muted,
                t.card_raised,
            )
        };

        let has_extra = self.badge.is_some() || self.dot.is_some();
        let mut btn = row()
            .key(self.key)
            .h(28.0)
            .min_w(if has_extra { 34.0 } else { ICON_BTN_W })
            .px(if has_extra { 7.0 } else { 0.0 })
            .gap(4.5)
            .center()
            .radius(7.0)
            .fill(fill)
            .border(1.0, border)
            .hover_fill(hover)
            .cursor(Cursor::Pointer)
            .role("button")
            .label(self.name)
            .help(self.tooltip)
            .on_press(on_click)
            .child(icons::svg(self.glyph, 15.0, fg));

        if let Some(dot_color) = self.dot {
            btn = btn.child(
                el().size(6.0, 6.0)
                    .radius(t.r_pill)
                    .fill(dot_color)
                    .a11y_hidden(),
            );
        }

        if let Some(b) = self.badge {
            btn = btn.child(
                el().min_w(16.0)
                    .h(16.0)
                    .px(4.5)
                    .center()
                    .radius(t.r_pill)
                    .fill(b.bg)
                    .border(1.0, b.border)
                    .a11y_hidden()
                    .child(
                        text(b.text)
                            .font(TextStyle::new(9.5, 620.0).mono().lh(11.0))
                            .color(b.fg),
                    ),
            );
        }

        btn
    }
}

fn room_status_dot(s: &DesktopState, room: &RoomState, t: &PocketTokens) -> El {
    let sess = s.app.session_by_id(room.header.id);
    let has_approval =
        !room.approvals.is_empty() || sess.is_some_and(|x| x.approval.is_some() || x.waiting);
    let has_error = sess.is_some_and(|x| x.is_failed() || x.limited.is_some())
        || room.live.limit.is_some();
    let is_busy = room.is_busy() || sess.is_some_and(|x| x.busy);

    if has_approval {
        el().size(14.0, 14.0)
            .radius(t.r_pill)
            .fill(t.warn_soft)
            .border(1.0, t.warn.alpha(0.55))
            .center()
            .child(el().size(6.0, 6.0).radius(t.r_pill).fill(t.warn))
    } else if has_error {
        el().size(14.0, 14.0)
            .radius(t.r_pill)
            .fill(t.err_soft)
            .border(1.0, t.err.alpha(0.55))
            .center()
            .child(el().size(6.0, 6.0).radius(t.r_pill).fill(t.err))
    } else if is_busy {
        el().size(14.0, 14.0)
            .radius(t.r_pill)
            .fill(t.brand_soft)
            .border(1.0, t.brand.alpha(0.45))
            .center()
            .child(el().size(6.5, 6.5).radius(t.r_pill).fill(t.brand))
    } else {
        el().size(8.0, 8.0)
            .radius(t.r_pill)
            .fill(Color::TRANSPARENT)
            .border(1.5, t.muted.alpha(0.65))
    }
}

/// Counts actively running or waiting subagents in a room (matching Pi Pocket Web's
/// topbar live pill predicate: strictly `busy || waiting`, never historical finished runs).
fn active_room_subagent_counts(room: &RoomState) -> (usize, usize) {
    let mut active = 0usize;
    let mut waiting = 0usize;
    for sub in &room.subagents {
        let is_waiting = sub.waiting.unwrap_or(false);
        if is_waiting {
            waiting += 1;
            active += 1;
        } else if sub.busy {
            active += 1;
        }
    }
    (active, waiting)
}

/// Side padding of the bar.
const BAR_PAD_X: f32 = 14.0;
/// Gap between the title column and the buttons.
const BAR_GAP: f32 = 10.0;
/// Gap between two buttons.
const RIGHT_GAP: f32 = 3.0;
/// Room the title column keeps before a button leaves the bar (web: `.title` is
/// `flex: 1 1 120px; min-width: 68px`, and the buttons go first).
const LEFT_MIN: f32 = 150.0;
/// A plain icon button.
const ICON_BTN_W: f32 = 28.0;
/// Under this bar width the subtitle uses its short forms ("wt").
const COMPACT_BAR_W: f32 = 640.0;

/// A button of the top bar that can move into the "More" menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Slot {
    Changes,
    Browser,
    Design,
    Files,
    Peeks,
    Subagents,
    Tags,
    Find,
    People,
    Split,
}

impl Slot {
    fn id(self) -> &'static str {
        match self {
            Slot::Changes => "changes",
            Slot::Browser => "browser",
            Slot::Design => "design",
            Slot::Files => "files",
            Slot::Peeks => "peeks",
            Slot::Subagents => "subagents",
            Slot::Tags => "tags",
            Slot::Find => "find",
            Slot::People => "people",
            Slot::Split => "split",
        }
    }
}

/// How the Changes button shows itself: the full pill, the pill with the count only, or an
/// icon with a count badge (web: `.changes-files` goes under 557 px).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ChangesLook {
    Full,
    Count,
    Icon,
}

/// One step that makes the buttons narrower, in order.
#[derive(Clone, Copy)]
enum Step {
    Changes(ChangesLook),
    Hide(Slot),
}

/// The order in which the bar gives up room. The title keeps a minimum first; `Menu` never
/// goes. The web keeps only the buttons with something to say and moves the rest into its
/// menu: Split, tags, Find and the panel toggles go first, the counts last.
const STEPS: &[Step] = &[
    Step::Changes(ChangesLook::Count),
    Step::Hide(Slot::Split),
    Step::Hide(Slot::Tags),
    Step::Hide(Slot::Find),
    Step::Hide(Slot::Peeks),
    Step::Hide(Slot::Files),
    Step::Hide(Slot::Browser),
    Step::Hide(Slot::Design),
    Step::Changes(ChangesLook::Icon),
    Step::Hide(Slot::People),
    Step::Hide(Slot::Subagents),
    Step::Hide(Slot::Changes),
];

/// Which buttons the bar shows and which go into the "More" menu.
#[derive(Clone, Debug, PartialEq)]
struct Fit {
    shown: Vec<Slot>,
    hidden: Vec<Slot>,
    changes: ChangesLook,
}

/// Width of the Changes button in each [`ChangesLook`].
#[derive(Clone, Copy, Debug)]
struct ChangesWidths {
    full: f32,
    count: f32,
    icon: f32,
}

impl ChangesWidths {
    fn get(self, look: ChangesLook) -> f32 {
        match look {
            ChangesLook::Full => self.full,
            ChangesLook::Count => self.count,
            ChangesLook::Icon => self.icon,
        }
    }
}

/// Fits the buttons (`items`, in display order, with their widths) and `Menu` (`menu_w`) next
/// to the title in a bar `bar_w` wide. With no width yet (the first layout), all buttons show.
fn fit_buttons(
    bar_w: Option<f32>,
    items: &[(Slot, f32)],
    changes: ChangesWidths,
    menu_w: f32,
) -> Fit {
    let mut fit = Fit {
        shown: items.iter().map(|(slot, _)| *slot).collect(),
        hidden: Vec::new(),
        changes: ChangesLook::Full,
    };
    let Some(bar_w) = bar_w else {
        return fit;
    };
    let budget = bar_w - 2.0 * BAR_PAD_X - BAR_GAP - LEFT_MIN;
    let need = |fit: &Fit| -> f32 {
        let mut w = menu_w;
        for (slot, item_w) in items {
            if fit.shown.contains(slot) {
                let item_w = if *slot == Slot::Changes {
                    changes.get(fit.changes)
                } else {
                    *item_w
                };
                w += item_w + RIGHT_GAP;
            }
        }
        if !fit.hidden.is_empty() {
            w += ICON_BTN_W + RIGHT_GAP;
        }
        w
    };
    for step in STEPS {
        if need(&fit) <= budget {
            break;
        }
        match *step {
            Step::Changes(look) => fit.changes = look,
            Step::Hide(slot) => {
                if let Some(pos) = fit.shown.iter().position(|s| *s == slot) {
                    fit.shown.remove(pos);
                    fit.hidden.push(slot);
                }
            }
        }
    }
    fit.hidden
        .sort_by_key(|slot| items.iter().position(|(s, _)| s == slot));
    fit
}

thread_local! {
    /// The room whose "More" menu is open. The menu lives only in the top bar, so its state
    /// lives here, with a generation that the top bar's memo reads.
    static MORE_OPEN: Cell<Option<ConversationId>> = const { Cell::new(None) };
    static MORE_GEN: Rc<Cell<u64>> = Rc::new(Cell::new(0));
}

fn more_open_for(room_id: ConversationId) -> bool {
    MORE_GEN.with(rune::memo::track_generation);
    MORE_OPEN.get() == Some(room_id)
}

fn set_more_open(open: Option<ConversationId>) {
    if MORE_OPEN.replace(open) != open {
        MORE_GEN.with(|g| g.set(g.get().wrapping_add(1)));
    }
}

/// Runs the action of a top bar button.
fn press_slot(s: &mut DesktopState, slot: Slot, room_id: ConversationId) {
    match slot {
        Slot::Changes => s.open_inspector(InspectorTab::Changes),
        Slot::Browser => s.open_inspector(InspectorTab::Browser),
        Slot::Design => s.run_named_action("design"),
        Slot::Files => s.open_inspector(InspectorTab::Files),
        Slot::Peeks => s.open_inspector(InspectorTab::Peeks),
        Slot::People => s.open_inspector(InspectorTab::People),
        Slot::Find => s.open_find(""),
        Slot::Split => s.toggle_split_pane(),
        Slot::Tags => {
            s.tag_edit_ids = vec![room_id];
            s.tag_edit_input.clear();
            s.open_overlay(Overlay::EditTags);
        }
        Slot::Subagents => {
            let default_open = s
                .app
                .rooms
                .get(&room_id)
                .is_some_and(|room| active_room_subagent_counts(room).1 > 0);
            let cur = s
                .team_bar_open
                .get(&room_id)
                .copied()
                .unwrap_or(default_open);
            s.team_bar_open.insert(room_id, !cur);
        }
    }
}

/// What a button in the "More" menu shows: icon, name, a note (a count), and whether its
/// panel is open.
struct MoreRow {
    slot: Slot,
    glyph: &'static Icon,
    name: String,
    note: Option<String>,
    active: bool,
}

fn render_more_menu(
    rows: Vec<MoreRow>,
    room_id: ConversationId,
    anchor: &str,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let mut menu = col()
        .key(format!("topbar-more-menu-{room_id}"))
        .anchored(anchor, Side::Bottom, Align::End, 6.0)
        .raise()
        .modal(true, |_: &mut DesktopState| set_more_open(None))
        .role("menu")
        .label("More session tools")
        .min_w(220.0)
        .max_w(300.0)
        .padding(5.0)
        .gap(1.0)
        .radius(t.r_card)
        .fill(t.panel)
        .border(1.0, t.hair_strong)
        .shadow(
            8.0,
            24.0,
            Color::BLACK.alpha(if t.is_light { 0.14 } else { 0.44 }),
        );

    for item in rows {
        let slot = item.slot;
        let mut line = row()
            .key(format!("topbar-more-item-{}-{room_id}", slot.id()))
            .w_full()
            .h(30.0)
            .px(9.0)
            .gap(9.0)
            .items_center()
            .radius(t.r_row)
            .fill(if item.active {
                t.brand_soft
            } else {
                Color::TRANSPARENT
            })
            .hover_fill(t.card_raised)
            .cursor(Cursor::Pointer)
            .role("menuitem")
            .label(item.name.clone())
            .on_press(move |s: &mut DesktopState| {
                set_more_open(None);
                press_slot(s, slot, room_id);
            })
            .child(icons::svg(
                item.glyph,
                15.0,
                if item.active { t.brand } else { t.muted },
            ))
            .child(
                text(item.name)
                    .font(k.ty.small_medium)
                    .color(if item.active { t.brand } else { t.text })
                    .truncate()
                    .grow(1.0)
                    .fluid(),
            );
        if let Some(note) = item.note {
            line = line.child(
                text(note)
                    .font(TextStyle::new(10.5, 540.0).mono().lh(13.0))
                    .color(t.faint)
                    .a11y_hidden(),
            );
        }
        menu = menu.child(line);
    }
    menu
}

/// Renders the compact conversation header topbar for the active room.
///
/// The bar reads its own width and fits its buttons by priority (web: `web/app.js` `Topbar`
/// and the `@container topbar` rules of `web/style.css`): the title keeps [`LEFT_MIN`], the
/// buttons that do not fit move into a "More" menu, and `Menu` is always the last button.
pub fn render_topbar(s: &DesktopState, room: &RoomState, k: &Kit) -> El {
    let t = k.ext::<PocketTokens>();
    let room_id = room.header.id;
    // The memo around the bar (`ui/mod.rs`) takes over the key of its root, so the bar reads
    // the width of an inner row. That row is as wide as the pane, whatever it holds.
    let row_key = format!("topbar-row-{room_id}");
    let bar_w = rune::memo::layout_with(&row_key, |r| (r[2] / 4.0).floor()).map(|q| q * 4.0);
    let compact = bar_w.is_some_and(|w| w < COMPACT_BAR_W);
    let cwd = if !room.header.cwd.is_empty() {
        room.header.cwd.as_str()
    } else {
        room.agent.cwd.as_str()
    };
    let folder_color = color_u32(folder_color_hex(cwd));
    let folder_name = cwd_basename(cwd);
    let is_subagent = room.header.kind == "subagent" || room.header.parent.is_some();
    let title = room.display_title();

    // Title line: status dot + clickable bold session title + plan pill
    let mut title_line = row()
        .key(format!("topbar-title-line-{room_id}"))
        .w_full()
        .min_w(0.0)
        .gap(7.0)
        .items_center()
        .child(room_status_dot(s, room, &t))
        .child(
            el().key(format!("topbar-title-btn-{room_id}"))
                .shrink()
                .min_w(0.0)
                .px(3.0)
                .py(3.5)
                .radius(t.r_row)
                .hover_fill(t.card)
                .cursor(Cursor::Pointer)
                .role("button")
                .label(format!("{title}: session actions"))
                .help("Session actions, rename & archive")
                .on_press(move |s: &mut DesktopState| {
                    s.open_overlay(Overlay::SessionActions {
                        session_id: room_id,
                    });
                })
                .child(
                    text(title)
                        .font(TextStyle::new(13.5, 620.0).lh(17.0))
                        .color(t.text)
                        .truncate()
                        .shrink()
                        .min_w(0.0),
                ),
        );

    if room.plan.as_ref().is_some_and(|p| p.on) {
        title_line = title_line.child(
            el().key(format!("topbar-plan-{room_id}"))
                .px(6.0)
                .py(1.5)
                .radius(t.r_pill)
                .fill(t.warn_soft)
                .border(1.0, t.warn.alpha(0.42))
                .hover_fill(t.warn.alpha(0.22))
                .cursor(Cursor::Pointer)
                .role("button")
                .label("Plan mode on: turn it off")
                .help("Plan mode active — click to toggle")
                .on_press(|s: &mut DesktopState| {
                    s.run_named_action("toggle-plan");
                })
                .child(text("Plan").font(k.ty.small_medium).color(t.warn)),
        );
    }

    // Subtitle line: Subagent parent jump + model pill, OR folder + git branch + worktree.
    // As on the web, the parent link gives up the room first (down to 72 pt, with an
    // ellipsis), then the model pill (at most 160 pt, down to 44 pt); the branch gives up room
    // before the folder.
    let mut sub_line = row()
        .key(format!("topbar-sub-line-{room_id}"))
        .w_full()
        .min_w(0.0)
        .clip_x()
        .gap(6.0)
        .items_center();

    if is_subagent {
        let parent_info = room
            .header
            .parent
            .as_ref()
            .map(|p| {
                let title = if p.title.trim().is_empty() {
                    s.app
                        .session_by_id(p.id)
                        .map(|x| x.display_title().to_string())
                        .unwrap_or_else(|| format!("Session #{}", p.id))
                } else {
                    p.title.clone()
                };
                (p.id, title)
            })
            .or_else(|| {
                let fam = FamilyIndex::build(&s.app.sessions);
                fam.parent_of(room_id).map(|pid| {
                    let title = s
                        .app
                        .session_by_id(pid)
                        .map(|x| x.display_title().to_string())
                        .unwrap_or_else(|| format!("Session #{pid}"));
                    (pid, title)
                })
            });

        if let Some((pid, ptitle)) = parent_info {
            let link_text = format!("subagent of {ptitle}");
            sub_line = sub_line.child(
                row()
                    .key(format!("topbar-subagent-parent-{pid}"))
                    .shrink_by(1000.0)
                    .min_w(72.0)
                    .h(20.0)
                    .px(5.0)
                    .items_center()
                    .radius(t.r_row)
                    .fill(Color::TRANSPARENT)
                    .hover_fill(t.card_raised)
                    .cursor(Cursor::Pointer)
                    .hit()
                    .role("button")
                    .label(format!("{link_text}: go back to it"))
                    .help(format!("Back to {ptitle}"))
                    .on_press(move |s: &mut DesktopState| {
                        s.switch_to_session(pid);
                    })
                    .child(
                        text(link_text)
                            .font(TextStyle::new(11.5, 450.0).lh(15.0))
                            .color(t.muted)
                            .truncate()
                            .fluid(),
                    ),
            );
        } else {
            sub_line = sub_line.child(
                text("subagent of ?")
                    .key(format!("topbar-subagent-parent-unknown-{room_id}"))
                    .font(TextStyle::new(11.5, 450.0).lh(15.0))
                    .color(t.muted)
                    .truncate()
                    .shrink()
                    .min_w(0.0),
            );
        }

        let model_label = room
            .agent
            .model_name
            .as_deref()
            .filter(|m| !m.trim().is_empty())
            .or_else(|| {
                room.agent
                    .model
                    .as_ref()
                    .map(|m| m.model_id.as_str())
                    .filter(|m| !m.is_empty())
            })
            .unwrap_or("Select model");

        sub_line = sub_line.child(
            row()
                .key(format!("topbar-subagent-model-{room_id}"))
                .shrink()
                .min_w(44.0)
                .max_w(160.0)
                .h(21.0)
                .px(7.0)
                .gap(4.0)
                .items_center()
                .radius(t.r_pill)
                .fill(t.card)
                .border(1.0, t.hair)
                .hover_fill(t.card_raised)
                .cursor(Cursor::Pointer)
                .role("button")
                .label(format!("{model_label}: change the subagent model"))
                .help(format!("Change subagent model ({})", icons::mod_chord("M")))
                .on_press(|s: &mut DesktopState| {
                    s.open_overlay(Overlay::ModelPicker);
                })
                .child(
                    text(model_label)
                        .font(TextStyle::new(10.5, 520.0).mono().lh(13.0))
                        .color(t.muted)
                        .truncate()
                        .fluid(),
                ),
        );
    } else {
        if !folder_name.is_empty() {
            sub_line = sub_line.child(
                row()
                    .key(format!("topbar-folder-{room_id}"))
                    .gap(4.5)
                    .items_center()
                    .shrink()
                    .min_w(40.0)
                    .help(cwd.to_string())
                    .child(el().size(6.0, 6.0).radius(2.0).fill(folder_color))
                    .child(
                        text(folder_name)
                            .font(TextStyle::new(11.0, 480.0).lh(14.0))
                            .color(t.muted)
                            .truncate()
                            .fluid(),
                    ),
            );
        }

        let branch_label = room
            .branch
            .as_ref()
            .map(|b| b.label())
            .or_else(|| room.header.worktree.as_ref().map(|w| w.branch.as_str()));

        if let Some(branch) = branch_label
            && !branch.is_empty()
        {
            sub_line = sub_line.child(
                row()
                    .key(format!("topbar-branch-{room_id}"))
                    .h(19.0)
                    .px(6.5)
                    .gap(4.0)
                    .items_center()
                    .shrink_by(2.0)
                    .min_w(44.0)
                    .radius(t.r_pill)
                    .fill(t.card)
                    .border(1.0, t.hair)
                    .hover_fill(t.card_raised)
                    .cursor(Cursor::Pointer)
                    .role("button")
                    .label(format!("{branch}: switch the Git branch"))
                    .help(format!("{branch}\nSwitch Git branch"))
                    .on_press(|s: &mut DesktopState| {
                        s.run_named_action("branch-picker");
                    })
                    .child(icons::svg(&icons::BRANCH, 12.0, t.muted))
                    .child(
                        text(branch)
                            .font(TextStyle::new(10.5, 500.0).mono().lh(13.0))
                            .color(t.muted)
                            .truncate()
                            .fluid(),
                    ),
            );
        }

        if room.header.worktree.is_some() {
            let cwd_owned = cwd.to_string();
            let wt_label = if compact { "wt" } else { "worktree" };
            sub_line = sub_line.child(
                el().key(format!("topbar-worktree-{room_id}"))
                    .h(19.0)
                    .px(6.0)
                    .center()
                    .radius(t.r_pill)
                    .fill(t.ok_soft)
                    .border(1.0, t.ok.alpha(0.38))
                    .hover_fill(t.ok.alpha(0.22))
                    .cursor(Cursor::Pointer)
                    .role("button")
                    .label(format!("{wt_label}: inspect the Git worktree"))
                    .help("Inspect Git worktree")
                    .on_press(move |s: &mut DesktopState| {
                        s.send_command(BackendCommand::LoadWorktreePreview {
                            conv_id: Some(room_id),
                            cwd: Some(cwd_owned.clone()),
                        });
                        s.open_overlay(Overlay::Worktree);
                    })
                    .child(
                        text(wt_label)
                            .font(TextStyle::new(10.0, 560.0).lh(12.0))
                            .color(t.ok),
                    ),
            );
        }
    }

    let left = col()
        .key(format!("topbar-left-{room_id}"))
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .clip_x()
        .gap(1.0)
        .justify_center()
        .child(title_line)
        .child(sub_line);

    // ── Right cluster: each button, its width, and its row in the "More" menu ──

    let mut buttons: Vec<(Slot, IconButton)> = Vec::new();
    let mut more_rows: Vec<MoreRow> = Vec::new();

    // 1. Changes: a pill with the diff size, or an icon button when nothing changed.
    let changed_count = room.changed_files_count();
    let changes_active = s.app.inspector == InspectorTab::Changes;
    let (total_add, total_del) = room.changes.as_ref().map_or((0u32, 0u32), |c| {
        c.files.iter().fold((0u32, 0u32), |(a, d), f| {
            (a + f.added.unwrap_or(0), d + f.removed.unwrap_or(0))
        })
    });
    let count_text = format_thousands(changed_count as u32);
    let files_word = if changed_count > 99 {
        format!("{count_text} files")
    } else if changed_count == 1 {
        "1 file changed".to_string()
    } else {
        format!("{changed_count} files changed")
    };
    let add_text = format!("+{}", format_thousands(total_add));
    let del_text = format!("-{}", format_thousands(total_del));
    let changes_name = if changed_count > 0 {
        let mut diff = String::new();
        if total_add > 0 {
            diff.push_str(&format!(" {add_text}"));
        }
        if total_del > 0 {
            diff.push_str(&format!(" {del_text}"));
        }
        format!("{files_word}{diff}: Changes panel")
    } else {
        "Changes panel".to_string()
    };
    let changes_btn = IconButton {
        key: format!("topbar-changes-{room_id}"),
        glyph: &icons::DIFF,
        name: changes_name,
        tooltip: "Toggle Changes & Diff inspector (Alt+E)".into(),
        active: changes_active,
        badge: (changed_count > 0).then(|| Badge {
            text: count_text.clone(),
            fg: t.muted,
            bg: t.well,
            border: t.hair,
        }),
        dot: None,
    };
    let changes_widths = if changed_count > 0 {
        let adds = if total_add > 0 {
            5.5 + text_w(&add_text, 11.0, true)
        } else {
            0.0
        };
        let dels = if total_del > 0 {
            5.5 + text_w(&del_text, 11.0, true)
        } else {
            0.0
        };
        let frame = 18.0 + 14.0 + 5.5;
        ChangesWidths {
            full: frame + text_w(&files_word, 11.0, false) + adds + dels,
            count: frame + text_w(&count_text, 11.0, true) + adds,
            icon: changes_btn.width(),
        }
    } else {
        ChangesWidths {
            full: ICON_BTN_W,
            count: ICON_BTN_W,
            icon: ICON_BTN_W,
        }
    };
    more_rows.push(MoreRow {
        slot: Slot::Changes,
        glyph: &icons::DIFF,
        name: "Changes".into(),
        note: (changed_count > 0).then(|| {
            if total_add > 0 || total_del > 0 {
                format!("{count_text} · {add_text} {del_text}")
            } else {
                count_text.clone()
            }
        }),
        active: changes_active,
    });
    buttons.push((Slot::Changes, changes_btn));

    // 2. Browser (when pocket-browser is on)
    let browser_enabled = has_extension(s, "pocket-browser")
        || room.browser.as_ref().is_some_and(|b| b.available);
    if browser_enabled {
        let browser_open = room.browser.as_ref().is_some_and(|b| b.open);
        let active = s.app.inspector == InspectorTab::Browser;
        buttons.push((
            Slot::Browser,
            IconButton {
                key: format!("topbar-browser-{room_id}"),
                glyph: &icons::GLOBE,
                name: if browser_open {
                    "Browser, a page is open".into()
                } else {
                    "Browser".into()
                },
                tooltip: "Toggle Live Browser preview (Alt+B)".into(),
                active,
                badge: None,
                dot: browser_open.then_some(t.ok),
            },
        ));
        more_rows.push(MoreRow {
            slot: Slot::Browser,
            glyph: &icons::GLOBE,
            name: "Browser".into(),
            note: browser_open.then(|| "open".to_string()),
            active,
        });
    }

    // 2b. Design Studio (when pocket-design is on or the room has HTML artifacts)
    let design_artifacts_count = s.design_artifacts_for(room_id).len();
    let design_enabled = has_extension(s, "pocket-design")
        || has_extension(s, "design")
        || design_artifacts_count > 0;
    if design_enabled {
        let active = s.app.inspector == InspectorTab::Design;
        let count = (design_artifacts_count > 0).then(|| design_artifacts_count.to_string());
        buttons.push((
            Slot::Design,
            IconButton {
                key: format!("topbar-design-{room_id}"),
                glyph: &icons::ARTIFACT,
                name: match &count {
                    Some(n) => format!("{n} designs: Design Studio"),
                    None => "Design Studio".into(),
                },
                tooltip: "Toggle Design Studio (/design-open)".into(),
                active,
                badge: count.clone().map(|text| Badge {
                    text,
                    fg: t.muted,
                    bg: t.well,
                    border: t.hair,
                }),
                dot: None,
            },
        ));
        more_rows.push(MoreRow {
            slot: Slot::Design,
            glyph: &icons::ARTIFACT,
            name: "Design Studio".into(),
            note: count,
            active,
        });
    }

    // 3. Files
    let files_active = s.app.inspector == InspectorTab::Files;
    buttons.push((
        Slot::Files,
        IconButton {
            key: format!("topbar-files-{room_id}"),
            glyph: &icons::FILE,
            name: "Files".into(),
            tooltip: "Toggle Workspace Files inspector".into(),
            active: files_active,
            badge: None,
            dot: None,
        },
    ));
    more_rows.push(MoreRow {
        slot: Slot::Files,
        glyph: &icons::FILE,
        name: "Files".into(),
        note: None,
        active: files_active,
    });

    // 4. Peeks
    let peeks_active = s.app.inspector == InspectorTab::Peeks;
    buttons.push((
        Slot::Peeks,
        IconButton {
            key: format!("topbar-peeks-{room_id}"),
            glyph: &icons::GRID,
            name: "Session peeks".into(),
            tooltip: "Toggle Live Session Peeks (Alt+P)".into(),
            active: peeks_active,
            badge: None,
            dot: None,
        },
    ));
    more_rows.push(MoreRow {
        slot: Slot::Peeks,
        glyph: &icons::GRID,
        name: "Session peeks".into(),
        note: None,
        active: peeks_active,
    });

    // 5. Subagents live pill: only while a subagent runs or waits (never the history).
    let (active_subagents, waiting_subagents) = active_room_subagent_counts(room);
    let subagents_bar_open = s
        .team_bar_open
        .get(&room_id)
        .copied()
        .unwrap_or(waiting_subagents > 0);
    let subagents_w = if active_subagents > 0 {
        let mut w = 16.0 + 14.0 + 5.0 + text_w(&active_subagents.to_string(), 11.0, true);
        if waiting_subagents > 0 {
            w += 5.0 + badge_w(&format!("!{waiting_subagents}"));
        }
        more_rows.push(MoreRow {
            slot: Slot::Subagents,
            glyph: &icons::CPU,
            name: "Active subagents".into(),
            note: Some(if waiting_subagents > 0 {
                format!("{active_subagents} · {waiting_subagents} waiting")
            } else {
                active_subagents.to_string()
            }),
            active: subagents_bar_open,
        });
        Some(w)
    } else {
        None
    };

    // 6. Tags
    let session_tags_count = s.app.session_tags.get(&room_id).map_or(0, Vec::len);
    let tags_active = s.overlay == Some(Overlay::EditTags);
    let tags_count = (session_tags_count > 0).then(|| session_tags_count.to_string());
    buttons.push((
        Slot::Tags,
        IconButton {
            key: format!("topbar-tags-{room_id}"),
            glyph: &icons::TAG,
            name: match &tags_count {
                Some(n) => format!("{n} session tags: edit them"),
                None => "Session tags: edit them".into(),
            },
            tooltip: if has_extension(s, "session-tags") || session_tags_count > 0 {
                format!("Edit session tags ({session_tags_count})")
            } else {
                "Edit session tags".into()
            },
            active: tags_active,
            badge: tags_count.clone().map(|text| Badge {
                text,
                fg: t.muted,
                bg: t.well,
                border: t.hair,
            }),
            dot: None,
        },
    ));
    more_rows.push(MoreRow {
        slot: Slot::Tags,
        glyph: &icons::TAG,
        name: "Edit session tags".into(),
        note: tags_count,
        active: tags_active,
    });

    // 7. Find
    let find_active = s.overlay == Some(Overlay::Find);
    buttons.push((
        Slot::Find,
        IconButton {
            key: format!("topbar-find-{room_id}"),
            glyph: &icons::SEARCH,
            name: "Find in session".into(),
            tooltip: format!("Find in session ({})", icons::mod_chord("F")),
            active: find_active,
            badge: None,
            dot: None,
        },
    ));
    more_rows.push(MoreRow {
        slot: Slot::Find,
        glyph: &icons::SEARCH,
        name: "Find in session".into(),
        note: Some(icons::mod_chord("F")),
        active: find_active,
    });

    // 8. People / Chat (subtle count pill; coral highlight only when unread)
    let online_count = if !room.presence.is_empty() {
        room.presence.len()
    } else if !room.viewers.is_empty() {
        room.viewers.len()
    } else {
        room.clients as usize
    };
    let seen = s.app.seen_at.get(&room_id).copied().unwrap_or(0);
    let chat_unread = s
        .app
        .session_by_id(room_id)
        .and_then(|x| x.chat_at)
        .is_some_and(|c| c > seen);
    let people_active = s.app.inspector == InspectorTab::People;
    let people_badge = (online_count > 0).then(|| {
        if chat_unread {
            Badge {
                text: online_count.to_string(),
                fg: t.brand_ink,
                bg: t.brand,
                border: t.brand.alpha(0.6),
            }
        } else {
            Badge {
                text: online_count.to_string(),
                fg: t.muted,
                bg: t.well,
                border: t.hair,
            }
        }
    });
    let mut people_name = if online_count > 0 {
        format!("{online_count} here: people, chat and notes")
    } else {
        "People, chat and notes".to_string()
    };
    if chat_unread {
        people_name.push_str(", new chat");
    }
    buttons.push((
        Slot::People,
        IconButton {
            key: format!("topbar-people-{room_id}"),
            glyph: &icons::USERS,
            name: people_name,
            tooltip: "Toggle People, Side Chat & Notes inspector".into(),
            active: people_active,
            badge: people_badge,
            dot: (chat_unread && online_count == 0).then_some(t.brand),
        },
    ));
    more_rows.push(MoreRow {
        slot: Slot::People,
        glyph: &icons::USERS,
        name: "People, chat and notes".into(),
        note: match (online_count, chat_unread) {
            (0, true) => Some("new chat".into()),
            (0, false) => None,
            (n, true) => Some(format!("{n} · new chat")),
            (n, false) => Some(n.to_string()),
        },
        active: people_active,
    });

    // 9. Split pane
    let split_active = s.app.split_session.is_some();
    buttons.push((
        Slot::Split,
        IconButton {
            key: format!("topbar-split-{room_id}"),
            glyph: &icons::SPLIT,
            name: "Split pane".into(),
            tooltip: format!("Toggle dual-pane split workspace ({})", icons::mod_chord("\\")),
            active: split_active,
            badge: None,
            dot: None,
        },
    ));
    more_rows.push(MoreRow {
        slot: Slot::Split,
        glyph: &icons::SPLIT,
        name: "Split pane".into(),
        note: Some(icons::mod_chord("\\")),
        active: split_active,
    });

    // Display order: the subagents pill sits after Peeks.
    let mut items: Vec<(Slot, f32)> = buttons.iter().map(|(slot, b)| (*slot, b.width())).collect();
    if let Some(w) = subagents_w {
        let at = items
            .iter()
            .position(|(slot, _)| *slot == Slot::Peeks)
            .map_or(items.len(), |p| p + 1);
        items.insert(at, (Slot::Subagents, w));
    }

    let menu_w = 16.0 + 15.0 + 5.0 + text_w("Menu", 13.0, false);
    let fit = fit_buttons(bar_w, &items, changes_widths, menu_w);

    let mut right = row()
        .key(format!("topbar-right-{room_id}"))
        .gap(RIGHT_GAP)
        .items_center();

    for (slot, _) in &items {
        if !fit.shown.contains(slot) {
            continue;
        }
        let slot = *slot;
        let node = match slot {
            Slot::Changes if changed_count > 0 && fit.changes != ChangesLook::Icon => {
                let pos = buttons
                    .iter()
                    .position(|(s, _)| *s == Slot::Changes)
                    .expect("Changes is always a button");
                let btn = buttons.remove(pos).1;
                render_changes_pill(
                    btn,
                    fit.changes,
                    &files_word,
                    (total_add > 0).then_some(add_text.as_str()),
                    (total_del > 0 && fit.changes == ChangesLook::Full)
                        .then_some(del_text.as_str()),
                    &t,
                    room_id,
                )
            }
            Slot::Subagents => render_subagents_pill(
                room_id,
                active_subagents,
                waiting_subagents,
                subagents_bar_open,
                &t,
            ),
            _ => {
                let pos = buttons
                    .iter()
                    .position(|(s, _)| *s == slot)
                    .expect("every slot but Subagents is a button");
                let btn = buttons.remove(pos).1;
                btn.render(&t, move |s: &mut DesktopState| press_slot(s, slot, room_id))
            }
        };
        right = right.child(node);
    }

    // The "More" button and its menu hold the buttons that do not fit.
    let more_open = !fit.hidden.is_empty() && more_open_for(room_id);
    let mut more_menu = None;
    if !fit.hidden.is_empty() {
        let more_key = format!("topbar-more-{room_id}");
        let hidden_rows: Vec<MoreRow> = more_rows
            .into_iter()
            .filter(|r| fit.hidden.contains(&r.slot))
            .collect();
        let attention = hidden_rows.iter().any(|r| {
            (r.slot == Slot::People && chat_unread)
                || (r.slot == Slot::Subagents && waiting_subagents > 0)
        });
        let names: Vec<&str> = hidden_rows.iter().map(|r| r.name.as_str()).collect();
        right = right.child(
            IconButton {
                key: more_key.clone(),
                glyph: &icons::MORE,
                name: "More session tools".into(),
                tooltip: format!("More: {}", names.join(", ")),
                active: more_open,
                badge: None,
                dot: attention.then_some(if waiting_subagents > 0 { t.warn } else { t.brand }),
            }
            .render(&t, move |_: &mut DesktopState| {
                let open = MORE_OPEN.get() == Some(room_id);
                set_more_open((!open).then_some(room_id));
            }),
        );
        if more_open {
            more_menu = Some(render_more_menu(hidden_rows, room_id, &more_key, k, &t));
        }
    }

    // Menu: always the last button, always in the bar.
    let menu_btn = row()
        .key(format!("topbar-menu-{room_id}"))
        .h(28.0)
        .px(8.0)
        .gap(5.0)
        .center()
        .radius(7.0)
        .fill(Color::TRANSPARENT)
        .hover_fill(t.card_raised)
        .cursor(Cursor::Pointer)
        .role("button")
        .label("Menu")
        .help("Session & App Menu (Settings, Extensions, Memory, Schedules, Providers)")
        .on_press(|s: &mut DesktopState| s.run_named_action("session-menu"))
        .child(icons::svg(&icons::MENU, 15.0, t.muted))
        .child(text("Menu").font(k.ty.small_medium).color(t.text));

    right = right.child(menu_btn);

    let mut bar = row()
        .key(row_key)
        .w_full()
        .h(52.0)
        .px(BAR_PAD_X)
        .gap(BAR_GAP)
        .items_center()
        .fill(t.pane)
        .border_sides([0.0, 0.0, 1.0, 0.0], t.hair)
        .child(left)
        .child(right);
    if let Some(menu) = more_menu {
        bar = bar.child(menu);
    }
    col()
        .key(format!("topbar-{room_id}"))
        .w_full()
        .child(bar)
}

/// The Changes pill with the diff size: the file count in words ([`ChangesLook::Full`]) or
/// as a number ([`ChangesLook::Count`]).
#[allow(clippy::too_many_arguments)]
fn render_changes_pill(
    btn: IconButton,
    look: ChangesLook,
    files_word: &str,
    add: Option<&str>,
    del: Option<&str>,
    t: &PocketTokens,
    room_id: ConversationId,
) -> El {
    let active = btn.active;
    let count = btn.badge.as_ref().map(|b| b.text.clone()).unwrap_or_default();
    let mut pill = row()
        .key(btn.key)
        .h(28.0)
        .px(9.0)
        .gap(5.5)
        .items_center()
        .radius(7.0)
        .fill(if active { t.brand_soft } else { t.card })
        .border(1.0, if active { t.brand.alpha(0.38) } else { t.hair })
        .hover_fill(if active {
            t.brand.alpha(0.22)
        } else {
            t.card_raised
        })
        .cursor(Cursor::Pointer)
        .role("button")
        .label(btn.name)
        .help(btn.tooltip)
        .on_press(move |s: &mut DesktopState| press_slot(s, Slot::Changes, room_id))
        .child(icons::svg(
            &icons::DIFF,
            14.0,
            if active { t.brand } else { t.muted },
        ));

    pill = pill.child(if look == ChangesLook::Full {
        text(files_word.to_string())
            .font(TextStyle::new(11.0, 520.0).lh(14.0))
            .color(if active { t.brand } else { t.text })
    } else {
        text(count)
            .font(TextStyle::new(11.0, 560.0).mono().lh(14.0))
            .color(if active { t.brand } else { t.text })
    });

    if let Some(add) = add {
        pill = pill.child(
            text(add.to_string())
                .font(TextStyle::new(11.0, 560.0).mono().lh(14.0))
                .color(t.ok)
                .a11y_hidden(),
        );
    }
    if let Some(del) = del {
        pill = pill.child(
            text(del.to_string())
                .font(TextStyle::new(11.0, 560.0).mono().lh(14.0))
                .color(t.err)
                .a11y_hidden(),
        );
    }
    pill
}

/// The live subagents pill: how many run, and how many wait for an answer.
fn render_subagents_pill(
    room_id: ConversationId,
    active: usize,
    waiting: usize,
    bar_open: bool,
    t: &PocketTokens,
) -> El {
    let accent = if waiting > 0 { t.warn } else { t.brand };
    let mut name = format!("{active} subagents running");
    if waiting > 0 {
        name.push_str(&format!(", {waiting} waiting"));
    }
    name.push_str(if bar_open {
        ": hide the subagents bar"
    } else {
        ": show the subagents bar"
    });

    let mut pill = row()
        .key(format!("topbar-subagents-live-{room_id}"))
        .h(28.0)
        .px(8.0)
        .gap(5.0)
        .items_center()
        .radius(7.0)
        .fill(if bar_open {
            t.brand_soft
        } else if waiting > 0 {
            t.warn_soft
        } else {
            t.card
        })
        .border(
            1.0,
            if waiting > 0 {
                t.warn.alpha(0.45)
            } else {
                t.brand.alpha(0.38)
            },
        )
        .hover_fill(if waiting > 0 {
            t.warn.alpha(0.20)
        } else {
            t.brand.alpha(0.20)
        })
        .cursor(Cursor::Pointer)
        .role("button")
        .label(name)
        .help("Toggle active subagents bar")
        .on_press(move |s: &mut DesktopState| press_slot(s, Slot::Subagents, room_id))
        .child(icons::svg(&icons::CPU, 14.0, accent))
        .child(
            text(active.to_string())
                .font(TextStyle::new(11.0, 620.0).mono().lh(13.0))
                .color(t.text),
        );

    if waiting > 0 {
        pill = pill.child(
            el().min_w(16.0)
                .h(16.0)
                .px(4.5)
                .center()
                .radius(t.r_pill)
                .fill(t.warn)
                .a11y_hidden()
                .child(
                    text(format!("!{waiting}"))
                        .font(TextStyle::new(9.5, 700.0).mono().lh(11.0))
                        .color(t.ink_on(t.warn)),
                ),
        );
    }

    pill
}

/// Renders the slim linked sessions & subagents shortcut bar directly below Topbar.
pub fn render_linked_sessions_bar(s: &DesktopState, room: &RoomState, k: &Kit) -> El {
    let room_id = room.header.id;
    let family = FamilyIndex::build(&s.app.sessions);

    let lead_id = family.parent_of(room_id);
    let children = family.children_of(room_id);
    let total_kids = family
        .nodes
        .get(&room_id)
        .map_or(children.len(), |n| n.end.saturating_sub(n.start + 1));
    let has_children = total_kids > 0;
    let subagent_count = room.subagents.len();

    if lead_id.is_none() && total_kids == 0 {
        return el().key("linked-sessions-hidden");
    }

    let t = k.ext::<PocketTokens>();
    let active_kids = family.active_kids(room_id);
    let total_descendants = total_kids;
    let att = family.family_attention(room_id);

    let mut bar = row()
        .key(format!("linked-sessions-bar-{room_id}"))
        .w_full()
        .px(18.0)
        .py(6.0)
        .gap(8.0)
        .items_center()
        .fill(t.panel.alpha(0.55))
        .border_sides([0.0, 0.0, 1.0, 0.0], t.hair);

    if let Some(pid) = lead_id {
        let lead_sess = s.app.session_by_id(pid);
        let lead_title = lead_sess
            .map(|x| x.display_title().to_string())
            .unwrap_or_else(|| format!("Session #{pid}"));

        let seen = s.app.seen_at.get(&pid).copied().unwrap_or(0);
        let lead_unread = lead_sess.is_some_and(|x| {
            x.ended_at.is_some_and(|e| e.max(x.updated_at) > seen)
                || x.chat_at.is_some_and(|c| c > seen)
        });

        let mut lead_btn = row()
            .key(format!("linked-lead-btn-{pid}"))
            .h(22.0)
            .px(7.0)
            .gap(5.0)
            .items_center()
            .radius(t.r_row)
            .fill(Color::TRANSPARENT)
            .hover_fill(t.card_raised)
            .cursor(Cursor::Pointer)
            .help(format!("Jump to lead session: {lead_title}"))
            .on_press(move |s: &mut DesktopState| {
                s.switch_to_session(pid);
            })
            .child(icons::svg(&icons::FORK, 13.0, t.muted))
            .child(text("Lead").font(k.ty.small).color(t.muted))
            .child(
                text(lead_title)
                    .font(k.ty.small_medium)
                    .color(t.text)
                    .truncate()
                    .max_w(220.0),
            );

        if lead_unread {
            lead_btn = lead_btn.child(el().size(6.0, 6.0).radius(t.r_pill).fill(t.brand));
        }

        bar = bar.child(lead_btn);
    }

    if has_children {
        let default_filter = if active_kids == 0 {
            "archived".to_string()
        } else {
            "all".to_string()
        };
        let label = if active_kids == 0 {
            format!("Archived links ({total_descendants})")
        } else {
            format!("{active_kids} linked")
        };

        let mut kids_btn = row()
            .key(format!("linked-kids-btn-{room_id}"))
            .h(22.0)
            .px(7.0)
            .gap(5.5)
            .items_center()
            .radius(t.r_row)
            .fill(Color::TRANSPARENT)
            .hover_fill(t.card_raised)
            .cursor(Cursor::Pointer)
            .help("Open Linked Sessions Family Explorer")
            .on_press(move |s: &mut DesktopState| {
                s.open_workspace_board(WorkspaceBoard::Family {
                    root_id: room_id,
                    filter: default_filter.clone(),
                    page: 0,
                });
            })
            .child(icons::svg(&icons::FORK, 13.0, t.muted))
            .child(
                text(label)
                    .font(k.ty.small_medium)
                    .color(if active_kids == 0 { t.muted } else { t.text }),
            );

        if att.waiting > 0 {
            kids_btn = kids_btn.child(
                el().px(5.5)
                    .py(1.0)
                    .radius(t.r_pill)
                    .fill(t.warn_soft)
                    .border(1.0, t.warn.alpha(0.38))
                    .child(
                        text(format!("{} waiting", att.waiting))
                            .font(TextStyle::new(10.0, 600.0).mono().lh(12.0))
                            .color(t.warn),
                    ),
            );
        }

        if att.failed > 0 {
            kids_btn = kids_btn.child(
                el().px(5.5)
                    .py(1.0)
                    .radius(t.r_pill)
                    .fill(t.err_soft)
                    .border(1.0, t.err.alpha(0.38))
                    .child(
                        text(format!("{} failed", att.failed))
                            .font(TextStyle::new(10.0, 600.0).mono().lh(12.0))
                            .color(t.err),
                    ),
            );
        }

        kids_btn = kids_btn.child(icons::svg(&icons::CHEVRON_RIGHT, 12.0, t.muted));

        bar = bar.child(kids_btn);
    }

    bar = bar.child(el().grow(1.0));

    let has_subagents_or_workers = subagent_count > 0
        || active_kids > 0
        || !s.app.subagents_board.is_empty();
    if has_subagents_or_workers {
        let mut board_pill = row()
            .key(format!("linked-subagents-board-{room_id}"))
            .h(22.0)
            .px(8.0)
            .gap(5.0)
            .items_center()
            .radius(t.r_pill)
            .fill(t.card.alpha(0.70))
            .border(1.0, t.hair)
            .hover_fill(t.card_raised)
            .cursor(Cursor::Pointer)
            .help("Open workspace-wide Subagents Board")
            .on_press(|s: &mut DesktopState| {
                s.open_workspace_board(WorkspaceBoard::Subagents);
            })
            .child(icons::svg(&icons::LAYERS, 12.5, t.muted))
            .child(
                text(if subagent_count > 0 {
                    "Subagents"
                } else {
                    "Subagents board"
                })
                .font(k.ty.small_medium)
                .color(t.muted),
            );

        if subagent_count > 0 {
            board_pill = board_pill.child(
                el().px(5.0)
                    .py(0.5)
                    .radius(t.r_pill)
                    .fill(t.well)
                    .child(
                        text(subagent_count.to_string())
                            .font(TextStyle::new(10.0, 540.0).mono().lh(12.0))
                            .color(t.faint),
                    ),
            );
        }

        board_pill = board_pill.child(icons::svg(&icons::ARROW_UP_RIGHT, 11.5, t.faint));
        bar = bar.child(board_pill);
    }

    bar
}

/// Renders the active floating toast notice as a top-center overlay (max 520 pt wide)
/// that does not shift page layout, pauses auto-dismiss on hover, and matches `web/notices.js`.
pub fn render_notices(s: &DesktopState, k: &Kit) -> El {
    let front = s.app.front_notice(s.notice_hovered_id);
    let has_undo_ids = !s.undo_archive_ids.is_empty();

    if front.is_none() && !has_undo_ids {
        return el().key("notices-empty");
    }

    let t = k.ext::<PocketTokens>();
    let (notice_id, message, level_lower, is_undo) = if let Some(n) = front {
        (
            n.id,
            n.message.clone(),
            n.level.to_ascii_lowercase(),
            n.label.as_deref() == Some("Undo") && has_undo_ids,
        )
    } else {
        let count = s.undo_archive_ids.len();
        let msg = if count == 1 {
            "Archived 1 session".to_string()
        } else {
            format!("Archived {count} sessions")
        };
        (0u64, msg, "info".to_string(), true)
    };

    let stacked_count = s.app.notices.len();
    let (accent, border, is_alert) = if level_lower.contains("err") || level_lower == "danger" {
        (t.err, t.err.alpha(0.45), true)
    } else if level_lower.contains("warn") {
        (t.warn, t.warn.alpha(0.45), true)
    } else {
        (t.brand, t.hair_strong, false)
    };

    let lead_icon = if is_alert {
        el().pt(2.0).child(icons::svg(&icons::ALERT, 15.0, accent))
    } else {
        el().pt(5.0).child(
            el().size(8.0, 8.0)
                .radius(t.r_pill)
                .fill(accent)
                .border(2.0, accent.alpha(0.22)),
        )
    };

    let dismiss_btn = el()
        .key(format!("notice-dismiss-{notice_id}"))
        .size(22.0, 22.0)
        .center()
        .radius(t.r_row)
        .fill(Color::TRANSPARENT)
        .hover_fill(t.card_raised)
        .cursor(Cursor::Pointer)
        .hit()
        .help("Dismiss notice")
        .on_press(move |st: &mut DesktopState| {
            if notice_id != 0 {
                st.dismiss_notice_by_id(notice_id);
            } else {
                st.undo_archive_ids.clear();
            }
        })
        .child(icons::svg(&icons::CLOSE, 13.0, t.muted));

    let mut card = row()
        .key(format!("notice-{notice_id}"))
        .w_full()
        .max_w(520.0)
        .min_h(44.0)
        .px(14.0)
        .py(11.0)
        .gap(11.0)
        .items_start()
        .radius(t.r_card)
        .fill(t.panel)
        .border(1.0, border)
        .shadow(
            8.0,
            24.0,
            Color::BLACK.alpha(if t.is_light { 0.14 } else { 0.44 }),
        )
        .hit()
        .on_hover_change(move |st: &mut DesktopState, inside: bool, tx: &mut Tx| {
            if notice_id != 0 {
                st.set_notice_hovered(notice_id, inside, tx);
            }
        })
        .child(lead_icon)
        .child(
            text(message)
                .key(format!("notice-text-{notice_id}"))
                .font(TextStyle::new(13.0, 500.0).lh(18.0))
                .color(t.text)
                .wrap()
                .wrap_anywhere()
                .grow(1.0)
                .shrink()
                .min_w(0.0),
        );

    if stacked_count > 1 {
        card = card.child(
            el().key("notices-clear-all")
                .px(6.0)
                .py(2.0)
                .radius(t.r_pill)
                .fill(t.well)
                .border(1.0, t.hair)
                .hover_fill(t.card_raised)
                .cursor(Cursor::Pointer)
                .hit()
                .help("Clear all notices")
                .on_press(|st: &mut DesktopState| {
                    st.clear_all_notices();
                })
                .child(
                    text(format!("+{}", stacked_count - 1))
                        .font(TextStyle::new(11.0, 540.0).mono().lh(14.0))
                        .color(t.muted),
                ),
        );
    }

    if is_undo {
        card = card.child(
            el().key("notice-undo-archive")
                .px(8.0)
                .py(2.0)
                .radius(t.r_pill)
                .fill(t.brand_soft)
                .border(1.0, t.brand.alpha(0.48))
                .hover_fill(t.brand.alpha(0.24))
                .cursor(Cursor::Pointer)
                .hit()
                .help("Restore archived session(s)")
                .on_press(move |st: &mut DesktopState| {
                    let ids = std::mem::take(&mut st.undo_archive_ids);
                    let restored = ids.len();
                    for id in ids {
                        st.dispatch(AppAction::UpdateSession {
                            id,
                            title: None,
                            archived: Some(false),
                        });
                    }
                    if notice_id != 0 {
                        st.dismiss_notice_by_id(notice_id);
                    }
                    if restored > 0 {
                        st.app.push_notice(
                            "info",
                            if restored == 1 {
                                "Restored 1 archived session".to_string()
                            } else {
                                format!("Restored {restored} archived sessions")
                            },
                        );
                    }
                })
                .child(text("Undo").font(k.ty.small_medium).color(t.brand)),
        );
    }

    card = card.child(dismiss_btn);

    col()
        .key("notices-overlay")
        .absolute(0.0, 0.0)
        .w_full()
        .pt(12.0)
        .px(10.0)
        .items_center()
        .child(card)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::text_flow::check::{assert_no_horizontal_overflow, rect_of};
    use pp_protocol::types::{ParentRef, SubagentSummary};

    #[test]
    fn format_thousands_inserts_commas() {
        assert_eq!(format_thousands(0), "0");
        assert_eq!(format_thousands(42), "42");
        assert_eq!(format_thousands(999), "999");
        assert_eq!(format_thousands(1_000), "1,000");
        assert_eq!(format_thousands(29_123), "29,123");
        assert_eq!(format_thousands(1_234_567), "1,234,567");
    }

    #[test]
    fn active_subagent_counts_ignore_finished_history() {
        let mut room = RoomState::default();
        for i in 1..=104 {
            room.subagents.push(SubagentSummary {
                conversation_id: i,
                name: format!("done-{i}"),
                busy: false,
                waiting: Some(false),
                ..Default::default()
            });
        }
        assert_eq!(active_room_subagent_counts(&room), (0, 0));

        room.subagents.push(SubagentSummary {
            conversation_id: 200,
            name: "worker-1".into(),
            busy: true,
            waiting: Some(false),
            ..Default::default()
        });
        room.subagents.push(SubagentSummary {
            conversation_id: 201,
            name: "worker-2".into(),
            busy: true,
            waiting: Some(true),
            ..Default::default()
        });
        assert_eq!(active_room_subagent_counts(&room), (2, 1));
    }

    // ── L-005: the top bar fits its width by priority ──

    const WIDE: ChangesWidths = ChangesWidths {
        full: 190.0,
        count: 80.0,
        icon: 50.0,
    };

    fn all_items() -> Vec<(Slot, f32)> {
        vec![
            (Slot::Changes, 190.0),
            (Slot::Browser, 40.0),
            (Slot::Design, 50.0),
            (Slot::Files, 28.0),
            (Slot::Peeks, 28.0),
            (Slot::Subagents, 60.0),
            (Slot::Tags, 50.0),
            (Slot::Find, 28.0),
            (Slot::People, 50.0),
            (Slot::Split, 28.0),
        ]
    }

    #[test]
    fn fit_shows_every_button_before_the_first_layout_and_in_a_wide_bar() {
        let items = all_items();
        for bar_w in [None, Some(1600.0)] {
            let fit = fit_buttons(bar_w, &items, WIDE, 66.0);
            assert!(fit.hidden.is_empty(), "{bar_w:?}: {fit:?}");
            assert_eq!(fit.changes, ChangesLook::Full);
            assert_eq!(fit.shown.len(), items.len());
        }
    }

    #[test]
    fn fit_gives_up_room_in_priority_order_and_keeps_the_title_minimum() {
        let items = all_items();
        let mut last_hidden = 0;
        for bar_w in (300..=1600).rev().step_by(20) {
            let bar_w = bar_w as f32;
            let fit = fit_buttons(Some(bar_w), &items, WIDE, 66.0);
            // The order of the steps: what goes once stays gone in every narrower bar.
            assert!(fit.hidden.len() >= last_hidden, "{bar_w}: {fit:?}");
            last_hidden = fit.hidden.len();
            let mut used = 66.0;
            for (slot, w) in &items {
                if fit.shown.contains(slot) {
                    used += RIGHT_GAP
                        + if *slot == Slot::Changes {
                            WIDE.get(fit.changes)
                        } else {
                            *w
                        };
                }
            }
            if !fit.hidden.is_empty() {
                used += RIGHT_GAP + ICON_BTN_W;
            }
            let left = bar_w - 2.0 * BAR_PAD_X - BAR_GAP - used;
            if !fit.shown.is_empty() {
                assert!(left >= LEFT_MIN, "{bar_w}: title gets {left} pt: {fit:?}");
            }
            // Hidden buttons stay in display order.
            let order: Vec<usize> = fit
                .hidden
                .iter()
                .map(|h| items.iter().position(|(s, _)| s == h).unwrap())
                .collect();
            assert!(order.windows(2).all(|w| w[0] < w[1]), "{fit:?}");
        }

        let fit = fit_buttons(Some(800.0), &items, WIDE, 66.0);
        assert_eq!(fit.changes, ChangesLook::Count, "the file count goes first");
        let fit = fit_buttons(Some(640.0), &items, WIDE, 66.0);
        assert!(fit.hidden.contains(&Slot::Split) && fit.hidden.contains(&Slot::Tags));
        assert!(fit.shown.contains(&Slot::Changes) && fit.shown.contains(&Slot::People));
        let fit = fit_buttons(Some(300.0), &items, WIDE, 66.0);
        assert!(fit.shown.is_empty(), "{fit:?}");
        assert_eq!(fit.hidden.len(), items.len());
    }

    /// The chat demo room with a long title, changes, a browser, designs, tags, people and
    /// two live subagents: every button of the bar wants room.
    fn busy_state() -> DesktopState {
        let mut st = DesktopState::new_with_demo(None, None, true);
        st.apply_scene("chat");
        st.app.session_tags.insert(
            101,
            vec!["polish".into(), "ui-bug".into(), "high-priority".into()],
        );
        let room = st.app.rooms.get_mut(&101).expect("demo room 101");
        room.header.title = "Pi Pocket Polish Audit & Layout Stress with a very long session \
            title that never ends"
            .into();
        room.changes = Some(
            serde_json::from_value(serde_json::json!({
                "files": [
                    { "path": "src/a.rs", "kind": "M", "added": 12034, "removed": 4321 },
                    { "path": "src/b.rs", "kind": "M", "added": 3, "removed": 1 },
                    { "path": "src/c.rs", "kind": "A", "added": 40 },
                ]
            }))
            .expect("changes fixture"),
        );
        room.browser = Some(
            serde_json::from_value(serde_json::json!({ "available": true, "open": true }))
                .expect("browser fixture"),
        );
        room.viewers = vec!["Owner".into(), "Alex".into(), "Sam".into()];
        for (i, waiting) in [(900, false), (901, true)] {
            room.subagents.push(SubagentSummary {
                conversation_id: i,
                name: format!("worker-{i}"),
                busy: true,
                waiting: Some(waiting),
                ..Default::default()
            });
        }
        st
    }

    fn subagent_state() -> DesktopState {
        let mut st = busy_state();
        let room = st.app.rooms.get_mut(&101).expect("demo room 101");
        room.header.kind = "subagent".into();
        room.header.title = "desktop-app-review".into();
        room.header.parent = Some(ParentRef {
            id: 7,
            title: "Pi Pocket Polish Audit & Layout Stress, the parent with a long title".into(),
        });
        st
    }

    fn bar_view(s: &DesktopState, _: &mut rune::Cx<DesktopState>) -> El {
        let k = crate::theme_kit::build_kit_cached_for_state(s);
        let room = s.app.rooms.get(&101).expect("demo room 101");
        col()
            .key("bar-host")
            .w_full()
            .h_full()
            .child(render_topbar(s, room, &k))
    }

    fn bar_runtime(st: DesktopState, width: f32) -> rune::Runtime<DesktopState> {
        let mut rt = rune::Runtime::new(st, bar_view, (width, 400.0), rune::Env::new(true, 1.0));
        for step in 0..4 {
            rt.frame(step as f64 * 0.5);
        }
        rt
    }

    fn inside(inner: [f32; 4], outer: [f32; 4]) -> bool {
        inner[0] >= outer[0] - 0.5
            && inner[0] + inner[2] <= outer[0] + outer[2] + 0.5
            && inner[2] > 0.0
    }

    fn has(rt: &rune::Runtime<DesktopState>, key: &str) -> bool {
        rt.elements()
            .iter()
            .any(|e| !e.exiting && e.key.as_deref() == Some(key))
    }

    #[test]
    fn menu_and_title_stay_in_the_bar_at_every_width() {
        let natural_model_w =
            rect_of(&bar_runtime(subagent_state(), 1600.0), "topbar-subagent-model-101")[2];
        for width in [360.0, 480.0, 640.0, 900.0] {
            for (label, st) in [("session", busy_state()), ("subagent", subagent_state())] {
                let rt = bar_runtime(st, width);
                let bar = rect_of(&rt, "topbar-row-101");
                let menu = rect_of(&rt, "topbar-menu-101");
                let title = rect_of(&rt, "topbar-title-btn-101");
                assert!(inside(menu, bar), "{label} {width}: Menu {menu:?} bar {bar:?}");
                assert!(inside(title, bar), "{label} {width}: title {title:?} bar {bar:?}");
                assert!(
                    title[2] >= 100.0,
                    "{label} {width}: the title keeps room, got {title:?}"
                );
                assert!(
                    menu[0] + menu[2] >= bar[0] + bar[2] - BAR_PAD_X - 1.0,
                    "{label} {width}: Menu is the last item: {menu:?} bar {bar:?}"
                );
                if label == "subagent" {
                    let link = rect_of(&rt, "topbar-subagent-parent-7");
                    assert!(inside(link, bar), "{width}: parent link {link:?}");
                    assert!(link[2] >= 70.0, "{width}: parent link keeps room: {link:?}");
                    let model = rect_of(&rt, "topbar-subagent-model-101");
                    assert!(inside(model, bar), "{width}: model pill {model:?}");
                    assert!(model[2] >= 44.0, "{width}: model pill keeps room: {model:?}");
                    if link[2] > 72.5 {
                        assert!(
                            model[2] >= natural_model_w - 0.5,
                            "{width}: the model pill shrinks only after the link: {model:?}"
                        );
                    }
                } else {
                    let branch_or_folder = ["topbar-branch-101", "topbar-folder-101"]
                        .into_iter()
                        .find(|k| has(&rt, k))
                        .expect("the subtitle shows the folder or the branch");
                    let r = rect_of(&rt, branch_or_folder);
                    assert!(r[2] >= 40.0, "{width}: {branch_or_folder} {r:?}");
                }
                assert_no_horizontal_overflow(&rt, "topbar-", &format!("{label} at {width}"));
                let hidden = !has(&rt, "topbar-split-101");
                assert_eq!(
                    has(&rt, "topbar-more-101"),
                    hidden,
                    "{label} {width}: More shows exactly when a button is hidden"
                );
            }
        }
    }

    #[test]
    fn a_wide_bar_shows_every_button_and_no_more_button() {
        let rt = bar_runtime(busy_state(), 1600.0);
        for key in [
            "topbar-changes-101",
            "topbar-browser-101",
            "topbar-files-101",
            "topbar-peeks-101",
            "topbar-subagents-live-101",
            "topbar-tags-101",
            "topbar-find-101",
            "topbar-people-101",
            "topbar-split-101",
            "topbar-menu-101",
        ] {
            assert!(has(&rt, key), "{key} must show at 1600 pt");
        }
        assert!(!has(&rt, "topbar-more-101"));
    }

    #[test]
    fn hidden_buttons_open_from_the_more_menu() {
        let mut rt = bar_runtime(busy_state(), 480.0);
        assert!(!has(&rt, "topbar-files-101"), "Files must move into More at 480 pt");
        rt.click("topbar-more-101");
        for step in 4..8 {
            rt.frame(step as f64 * 0.5);
        }
        assert!(has(&rt, "topbar-more-menu-101"), "More opens its menu");
        assert!(has(&rt, "topbar-more-item-split-101"));
        assert!(has(&rt, "topbar-more-item-files-101"));
        rt.click("topbar-more-item-files-101");
        for step in 8..12 {
            rt.frame(step as f64 * 0.5);
        }
        assert_eq!(rt.state.app.inspector, InspectorTab::Files);
        assert!(!has(&rt, "topbar-more-menu-101"), "a pick closes the menu");
    }

    #[test]
    fn every_bar_button_has_a_name() {
        let rt = bar_runtime(busy_state(), 1600.0);
        let audit = rt.a11y_audit();
        let unnamed: Vec<String> = audit
            .iter()
            .filter(|i| i.key.as_deref().is_some_and(|k| k.starts_with("topbar-")))
            .filter(|i| {
                matches!(
                    i.rule.as_str(),
                    "unnamed-control" | "label-in-name-mismatch" | "focus-role-mismatch"
                )
            })
            .map(|i| format!("{i:?}"))
            .collect();
        assert!(unnamed.is_empty(), "{unnamed:#?}");
    }

    /// The whole window: at 900x700, and at 1280x800 with Changes open, `Menu` and the title
    /// stay in the window, and the "More" menu opens over the transcript.
    #[test]
    fn bar_fits_the_window_and_more_opens_over_the_transcript() {
        for (w, h, changes_open) in [(900.0, 700.0, false), (1280.0, 800.0, true)] {
            let mut st = busy_state();
            if changes_open {
                st.open_inspector(InspectorTab::Changes);
            }
            let mut rt = rune::Runtime::new(
                st,
                crate::ui::render_root,
                (w, h),
                rune::Env::new(true, 1.0),
            );
            for step in 0..4 {
                rt.frame(step as f64 * 0.5);
            }
            let label = format!("{w}x{h} changes={changes_open}");
            let menu = rect_of(&rt, "topbar-menu-101");
            let title = rect_of(&rt, "topbar-title-btn-101");
            assert!(menu[0] + menu[2] <= w + 0.5, "{label}: Menu {menu:?}");
            assert!(title[2] >= 100.0, "{label}: title {title:?}");
            assert_no_horizontal_overflow(&rt, "topbar-", &label);
            assert!(has(&rt, "topbar-more-101"), "{label}: some buttons must move into More");

            rt.click("topbar-more-101");
            for step in 4..8 {
                rt.frame(step as f64 * 0.5);
            }
            let item = rt
                .elements()
                .into_iter()
                .rev()
                .find(|e| {
                    !e.exiting
                        && e.key
                            .as_deref()
                            .is_some_and(|k| k.starts_with("topbar-more-item-"))
                })
                .unwrap_or_else(|| panic!("{label}: the More menu must open"));
            let r = item.rect;
            assert!(r[1] > 52.0, "{label}: the item sits below the bar, over the transcript");
            assert!(r[0] >= 0.0 && r[0] + r[2] <= w + 0.5, "{label}: menu item {r:?}");
            let hit = rt
                .element_at(r[0] + r[2] / 2.0, r[1] + r[3] / 2.0)
                .unwrap_or_else(|| panic!("{label}: nothing at the menu item"));
            assert!(
                format!("{hit:?}").contains("topbar-more-item-"),
                "{label}: the menu must be on top: {hit:?}"
            );
            let key = item.key.clone().expect("keyed item");
            rt.click(&key);
            for step in 8..12 {
                rt.frame(step as f64 * 0.5);
            }
            assert!(!has(&rt, "topbar-more-menu-101"), "{label}: a pick closes the menu");
        }
    }
}
