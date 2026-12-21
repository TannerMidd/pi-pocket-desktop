use pp_design::TypeScale;
use pp_protocol::types::ConversationId;
use pp_state::family::FamilyIndex;
use pp_state::{InspectorTab, RoomState, SessionMark, folder_color_hex};
use rune::{Align, Color, Cursor, El, Icon, IntoPressHandler, Side, col, el, row, text};
use rune_kit::{Kit, headless};

#[path = "notices.rs"]
pub mod notices;

pub use self::notices::render_notices;

use crate::app_state::{DesktopState, Overlay, WorkspaceBoard};
use crate::text_flow::TextFlow;
use crate::theme_kit::{PocketTokens, color_u32};
use crate::ui::icons;
use crate::ui::working_mark::{WorkingKind, working_mark};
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
    mark: SessionMark,
    folder_color: Color,
    sess_id: ConversationId,
    t: &PocketTokens,
) -> El {
    match mark {
        SessionMark::Waiting => el().size(7.0, 7.0).radius(t.r_pill).fill(t.warn),
        SessionMark::Limited => el()
            .size(7.5, 7.5)
            .radius(t.r_pill)
            .fill(Color::TRANSPARENT)
            .border(1.4, t.warn)
            .center()
            .child(el().size(2.5, 2.5).radius(t.r_pill).fill(t.warn)),
        // OWN-1c: the web's working square (`web/style.css:8823-8859`), not a dot that reads as
        // "not read".
        SessionMark::Working => working_mark(
            WorkingKind::Quadrant,
            8.0,
            folder_color,
            &format!("tab-working-{sess_id}"),
            t,
        ),
        SessionMark::Failed => el().size(7.0, 7.0).radius(t.r_pill).fill(t.err),
        SessionMark::FailedSeen => el()
            .size(7.0, 7.0)
            .radius(t.r_pill)
            .fill(Color::TRANSPARENT)
            .border(1.4, t.err.alpha(0.65)),
        SessionMark::Fresh => el().size(7.0, 7.0).radius(t.r_pill).fill(folder_color),
        SessionMark::Seen => el()
            .size(7.0, 7.0)
            .radius(t.r_pill)
            .fill(Color::TRANSPARENT)
            .border(1.5, folder_color.alpha(0.65)),
    }
}

/// A tab's mark: the session's mark, and "working" while it runs commands in the background too
/// (web `tabState`, `web/tab-order.js:24-38`: `session.busy || session.background > 0`).
fn tab_mark(
    priority: &pp_state::Priority<'_>,
    sess: &pp_state::types::SessionListItem,
) -> SessionMark {
    let mark = priority.session_mark(sess);
    match mark {
        SessionMark::Waiting | SessionMark::Limited | SessionMark::Working => mark,
        _ if sess.background.unwrap_or(0) > 0 => SessionMark::Working,
        _ => mark,
    }
}

/// Renders the horizontal numbered session tabs strip (`1..9`).
/// Returns an empty zero-height element when hidden or when no sessions exist.
pub fn render_session_tabs(s: &DesktopState, k: &Kit) -> El {
    if !s.app.show_session_tabs || s.app.sessions.is_empty() {
        return el();
    }

    let t = k.ext::<PocketTokens>();
    let ordered = s.app.ordered_sessions_for_shortcuts();
    if ordered.is_empty() {
        return el();
    }

    let tabs: Vec<_> = ordered.into_iter().take(9).collect();
    let tab_count = tabs.len();
    let tab_ids: std::rc::Rc<[ConversationId]> = tabs.iter().map(|sess| sess.id).collect();

    let mut strip = row()
        .key("session-tabs-scroll")
        .role("tablist")
        .label("Sessions")
        .orientation(rune::Orientation::Horizontal)
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .h_full()
        .items_center()
        .gap(4.0)
        .scroll_x();

    let priority = pp_state::Priority::new(&s.app);
    for (idx, sess) in tabs.into_iter().enumerate() {
        let sess_id = sess.id;
        let is_active = s.app.active_session == Some(sess_id);
        let folder_color = color_u32(folder_color_hex(&sess.cwd));

        let mark = tab_mark(&priority, sess);
        let title = sess.display_title();
        let state_word = match mark {
            SessionMark::Waiting => ", needs you",
            SessionMark::Limited => ", rate limited",
            SessionMark::Working => ", working",
            SessionMark::Failed => ", failed",
            SessionMark::Fresh => ", unread",
            SessionMark::FailedSeen | SessionMark::Seen => "",
        };
        let tab_name = format!("{title}{state_word}, tab {}", idx + 1);

        let tab_fill = if is_active {
            t.card_raised
        } else {
            Color::TRANSPARENT
        };

        let tab_body = row()
            .key(format!("session-tab-{sess_id}"))
            .h(26.0)
            .min_w(24.0)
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
                } else {
                    Color::TRANSPARENT
                },
            )
            .hover_fill(if is_active { t.card_raised } else { t.card })
            .help(format!(
                "[{}] {} · {}",
                idx + 1,
                title,
                sess.folder_basename()
            ))
            .child(
                el().w(3.0)
                    .h(14.0)
                    .radius(t.r_pill)
                    .fill(if is_active {
                        folder_color
                    } else {
                        folder_color.alpha(0.65)
                    })
                    .a11y_hidden(),
            )
            .child(if s.alt_held {
                el().key(format!("session-tab-alt-num-{sess_id}"))
                    .min_w(16.0)
                    .h(16.0)
                    .px(4.0)
                    .center()
                    .radius(k.ext::<pp_design::DesignTokens>().radius.tag)
                    .fill(t.brand_soft)
                    .border(1.0, t.brand.alpha(0.5))
                    .a11y_hidden()
                    .child(
                        text(format!("{}", idx + 1))
                            .font(TypeScale::chrome().badge.mono())
                            .color(t.brand),
                    )
            } else {
                el().key(format!("session-tab-num-{sess_id}"))
                    .a11y_hidden()
                    .child(
                        text(format!("{}", idx + 1))
                            .font(TypeScale::chrome().keycap)
                            .color(if is_active { t.muted } else { t.faint }),
                    )
            })
            .child(tab_status_dot(mark, folder_color, sess_id, &t).a11y_hidden())
            .child(
                text(title)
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

        let nav_ids = std::rc::Rc::clone(&tab_ids);
        let tab = crate::ui::sheets_settings::widgets::sheet_button(
            tab_body,
            tab_name,
            false,
            k,
            move |s: &mut DesktopState| {
                s.select_session(sess_id);
            },
        )
        .role("tab")
        .checked(is_active)
        .position_in_set(idx + 1, tab_count)
        .on_key(move |_s: &mut DesktopState, ev: &rune::KeyEvent, tx: &mut rune::Tx| {
            if ev.mods != rune::Mods::NONE || nav_ids.len() <= 1 {
                return false;
            }
            let target_idx = match ev.key {
                rune::Key::Right => (idx + 1) % nav_ids.len(),
                rune::Key::Left => (idx + nav_ids.len() - 1) % nav_ids.len(),
                rune::Key::Home => 0,
                rune::Key::End => nav_ids.len() - 1,
                _ => return false,
            };
            let target_key = format!("session-tab-{}", nav_ids[target_idx]);
            tx.focus(target_key.clone(), true);
            tx.scroll_into_view_in("session-tabs-scroll", target_key);
            true
        });

        strip = strip.child(tab);
    }

    let new_tab_btn = crate::ui::sheets_settings::widgets::sheet_button(
        el().key("session-tab-new")
            .size(24.0, 24.0)
            .center()
            .radius(t.r_row)
            .fill(Color::TRANSPARENT)
            .hover_fill(t.card_raised)
            .help("New Session")
            .child(icons::svg(&icons::PLUS, 13.5, t.muted).a11y_hidden()),
        "New Session",
        false,
        k,
        |s: &mut DesktopState| {
            s.run_named_action("new-session");
        },
    );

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
    (9.0 + text_w(text, TypeScale::chrome().badge.size, true)).max(16.0)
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

    fn render<M>(
        self,
        k: &Kit,
        t: &PocketTokens,
        on_click: impl IntoPressHandler<M>,
    ) -> El {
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

        let design = k.ext::<pp_design::DesignTokens>();
        let has_extra = self.badge.is_some() || self.dot.is_some();
        let mut btn = row()
            .key(self.key)
            .h(28.0)
            .motion(design.motion.control_spring())
            .min_w(if has_extra { 34.0 } else { ICON_BTN_W })
            .px(if has_extra { 7.0 } else { 0.0 })
            .gap(4.5)
            .center()
            .radius(design.radius.control)
            .fill(fill)
            .border(1.0, border)
            .hover_fill(hover)
            .help(self.tooltip)
            .child(icons::svg(self.glyph, 15.0, fg).a11y_hidden());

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
                            .font(TypeScale::chrome().badge.mono())
                            .color(b.fg),
                    ),
            );
        }

        // X-199: top-bar icon buttons are keyboard buttons (Tab stop, focus ring, Return and
        // Space) so any dialog or menu they open returns focus to them on close.
        let content = pp_design::focus_ring(btn.cursor(Cursor::Pointer).hit(), &design);
        headless::Button::new(content)
            .label(self.name)
            .press_on_return(true)
            .on_press(on_click)
            .build()
    }
}

/// The open session's mark. Its own run, its live subagents and its working linked sessions make
/// it "working" (web `stateMark`, `web/sessions.js:937-976`); so do its running background
/// commands, as the web's status says "Working" for them (`sessionStatus`,
/// `web/sessions.js:1233-1246`), unless a failed run is not read yet (`:1221-1223`).
pub(crate) fn room_status_mark(s: &DesktopState, room: &RoomState) -> SessionMark {
    let priority = pp_state::Priority::new(&s.app);
    let sess = s.app.session_by_id(room.header.id);
    let base = sess
        .map(|sess| priority.session_mark(sess))
        .unwrap_or(SessionMark::Seen);
    let background =
        sess.is_some_and(|sess| priority.work_state(sess) == Some(pp_state::Work::Working));

    if !room.approvals.is_empty() || base == SessionMark::Waiting {
        SessionMark::Waiting
    } else if room.live.limit.is_some() || base == SessionMark::Limited {
        SessionMark::Limited
    } else if room.is_busy()
        || base == SessionMark::Working
        || (background && base != SessionMark::Failed)
    {
        SessionMark::Working
    } else {
        base
    }
}

fn room_status_dot(
    s: &DesktopState,
    room: &RoomState,
    folder_color: Color,
    t: &PocketTokens,
) -> El {
    match room_status_mark(s, room) {
        SessionMark::Waiting => el()
            .size(14.0, 14.0)
            .radius(t.r_pill)
            .fill(t.warn_soft)
            .border(1.0, t.warn.alpha(0.55))
            .center()
            .child(el().size(6.0, 6.0).radius(t.r_pill).fill(t.warn)),
        SessionMark::Limited => el().size(14.0, 14.0).center().child(
            el().size(8.0, 8.0)
                .radius(t.r_pill)
                .fill(Color::TRANSPARENT)
                .border(1.4, t.warn)
                .center()
                .child(el().size(2.5, 2.5).radius(t.r_pill).fill(t.warn)),
        ),
        // OWN-1c: the web's working square (`web/style.css:8823-8859`), in the folder's colour, as the web
        // `.state-mark.working` (`currentColor`, X-125).
        SessionMark::Working => el().size(14.0, 14.0).center().child(working_mark(
            WorkingKind::Quadrant,
            10.0,
            folder_color,
            &format!("topbar-working-{}", room.header.id),
            t,
        )),
        SessionMark::Failed => el()
            .size(14.0, 14.0)
            .radius(t.r_pill)
            .fill(t.err_soft)
            .border(1.0, t.err.alpha(0.55))
            .center()
            .child(el().size(6.0, 6.0).radius(t.r_pill).fill(t.err)),
        SessionMark::FailedSeen => el().size(14.0, 14.0).center().child(
            el().size(7.5, 7.5)
                .radius(t.r_pill)
                .fill(Color::TRANSPARENT)
                .border(1.4, t.err.alpha(0.65)),
        ),
        SessionMark::Fresh => el()
            .size(14.0, 14.0)
            .center()
            .child(el().size(7.0, 7.0).radius(t.r_pill).fill(folder_color)),
        SessionMark::Seen => el()
            .size(8.0, 8.0)
            .radius(t.r_pill)
            .fill(Color::TRANSPARENT)
            .border(1.5, t.muted.alpha(0.65)),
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
    Artifacts,
    Agy,
    Files,
    Peeks,
    Subagents,
    Tags,
    Find,
    People,
}

impl Slot {
    fn layout_id(self) -> &'static str {
        match self {
            Slot::Changes => "core:changes",
            Slot::Browser => "core:browser",
            Slot::Design => "ext:design:design",
            Slot::Agy => "ext:antigravity:runs",
            Slot::Artifacts => "core:artifacts",
            Slot::Files => "core:files",
            Slot::Peeks => "core:peeks",
            Slot::Subagents => "core:subagents",
            Slot::Tags => "ext:session-tags:edit",
            Slot::Find => "desktop:find",
            Slot::People => "core:people",
        }
    }

    fn id(self) -> &'static str {
        match self {
            Slot::Tags => "tags",
            Slot::Agy => "agy",
            _ => self.layout_id().rsplit(':').next().unwrap_or_default(),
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
/// menu: tags, Find and the panel toggles go first, the counts last.
const STEPS: &[Step] = &[
    Step::Changes(ChangesLook::Count),
    Step::Hide(Slot::Tags),
    Step::Hide(Slot::Find),
    Step::Hide(Slot::Peeks),
    Step::Hide(Slot::Files),
    Step::Hide(Slot::Browser),
    Step::Hide(Slot::Design),
    Step::Hide(Slot::Artifacts),
    Step::Hide(Slot::Agy),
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

/// Open state and anchor key of the top bar's "More" overflow menu (X-26).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct TopbarMoreMenu {
    pub room_id: ConversationId,
    pub anchor_key: String,
}

/// Runs the action of a top bar button.
fn press_slot(s: &mut DesktopState, slot: Slot, room_id: ConversationId) {
    match slot {
        Slot::Changes => s.open_inspector(InspectorTab::Changes),
        Slot::Browser => s.open_inspector(InspectorTab::Browser),
        Slot::Design => s.run_named_action("design"),
        Slot::Artifacts => s.run_named_action("session-artifacts"),
        Slot::Agy => crate::ui::overlays::run_parity_or_named_action(s, "agy-runs"),
        Slot::Files => s.open_inspector(InspectorTab::Files),
        Slot::Peeks => s.toggle_peeks(),
        Slot::People => s.open_inspector(InspectorTab::People),
        Slot::Find => s.open_find(""),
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
    fallback_to_composer: bool,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let menu = col()
        .key(format!("topbar-more-menu-{room_id}"))
        .anchored(anchor, Side::Bottom, Align::End, 6.0)
        .raise()
        .modal(true, |s: &mut DesktopState| {
            s.topbar_more_menu = None;
        })
        // X-233: when the More menu closes and focus lands back inside `root-workspace` (for
        // example via the composer fallback), `root-workspace`'s focus-within stays `true`, so
        // record that the workspace now has focus once it is outside any in-workspace modal.
        .on_focus_within_change(|s: &mut DesktopState, within: bool, tx: &mut rune::Tx| {
            if !within
                && tx.focused().is_some()
                && tx.focus_within("root-workspace")
                && !super::focus_in_workspace_modal(tx)
            {
                s.workspace_had_focus = true;
            }
        })
        .role("menu")
        .label("More session tools")
        .min_w(220.0)
        .max_w(300.0)
        .padding(5.0)
        .gap(1.0)
        .radius(t.r_card)
        .fill(t.panel);
    let mut menu = k.ext::<pp_design::DesignTokens>().elevation.pop.apply(menu);
    // X-203: match the T-74 overlay rule on the More menu's own modal root: when nothing had
    // focus before it opened, return focus to the composer; with an opener, Rune's modal layer
    // gives focus back to it.
    if fallback_to_composer {
        menu = menu.focus_return(super::COMPOSER_FOCUS);
    }

    for item in rows {
        let slot = item.slot;
        let label = item.name.clone();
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
            .child(
                icons::svg(
                    item.glyph,
                    15.0,
                    if item.active { t.brand } else { t.muted },
                )
                .a11y_hidden(),
            )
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
                    .font(TypeScale::chrome().keycap)
                    .color(t.faint)
                    .a11y_hidden(),
            );
        }
        // X-232: More menu rows are keyboard-focusable controls with focus ring and Return/Space.
        let line = crate::ui::sheets_settings::widgets::sheet_button(
            line,
            label,
            false,
            k,
            move |s: &mut DesktopState| {
                s.topbar_more_menu = None;
                press_slot(s, slot, room_id);
            },
        )
        .role("menuitem");
        menu = menu.child(line);
    }
    super::motion::menu(menu, -5.0)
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
    let is_missing = room.missing.is_some();
    let is_subagent = !is_missing && (room.header.kind == "subagent" || room.header.parent.is_some());
    let title = if is_missing {
        "Not found"
    } else {
        room.display_title()
    };

    // Title line: status dot + clickable bold session title (or plain "Not found" when removed) + plan pill
    let title_el = if is_missing {
        el().key(format!("topbar-title-btn-{room_id}"))
            .shrink()
            .min_w(0.0)
            .px(3.0)
            .py(3.5)
            .child(
                text(title)
                    .font(TypeScale::chrome().section.lh(17.0))
                    .color(t.text)
                    .truncate()
                    .shrink()
                    .min_w(0.0),
            )
    } else {
        crate::ui::sheets_settings::widgets::sheet_button(
            el().key(format!("topbar-title-btn-{room_id}"))
                .shrink()
                .min_w(0.0)
                .px(3.0)
                .py(3.5)
                .radius(t.r_row)
                .hover_fill(t.card)
                .help("Session actions, rename & archive")
                .child(
                    text(title)
                        .font(TypeScale::chrome().section.lh(17.0))
                        .color(t.text)
                        .truncate()
                        .shrink()
                        .min_w(0.0),
                ),
            format!("{title}: session actions"),
            false,
            k,
            move |s: &mut DesktopState| {
                s.open_overlay(Overlay::SessionActions {
                    session_id: room_id,
                });
            },
        )
    };

    let mut title_line = row()
        .key(format!("topbar-title-line-{room_id}"))
        .w_full()
        .min_w(0.0)
        .gap(7.0)
        .items_center()
        .child(room_status_dot(s, room, folder_color, &t))
        .child(title_el);

    if room.plan.as_ref().is_some_and(|p| p.on) {
        // X-324: keep the compact visual Plan pill inside a 24 pt hit box so the 52 pt bar
        // keeps its height while meeting the 24x24 pt target minimum.
        let chip = el()
            .px(6.0)
            .py(1.5)
            .center()
            .radius(t.r_pill)
            .fill(t.warn_soft)
            .border(1.0, t.warn.alpha(0.42))
            .group_fill(t.warn.alpha(0.22))
            .child(text("Plan").font(k.ty.small_medium).color(t.warn));
        title_line = title_line.child(crate::ui::sheets_settings::widgets::sheet_button(
            el().key(format!("topbar-plan-{room_id}"))
                .min_w(24.0)
                .h(24.0)
                .center()
                .radius(t.r_pill)
                .hover_group()
                .help("Plan mode active — click to toggle")
                .child(chip),
            "Plan mode on: turn it off",
            false,
            k,
            |s: &mut DesktopState| {
                s.run_named_action("toggle-plan");
            },
        ));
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
            let label = format!("{link_text}: go back to it");
            // X-324: keep the 20 pt visual link inside a 24 pt hit box so the 52 pt bar keeps
            // its look while meeting the 24x24 pt target minimum.
            let chip = row()
                .h(20.0)
                .px(5.0)
                .items_center()
                .shrink()
                .min_w(0.0)
                .radius(t.r_row)
                .fill(Color::TRANSPARENT)
                .group_fill(t.card_raised)
                .child(
                    text(link_text)
                        .font(TypeScale::chrome().status.lh(15.0))
                        .color(t.muted)
                        .truncate()
                        .fluid(),
                );
            sub_line = sub_line.child(crate::ui::sheets_settings::widgets::sheet_button(
                row()
                    .key(format!("topbar-subagent-parent-{pid}"))
                    .shrink_by(1000.0)
                    .min_w(72.0)
                    .h(24.0)
                    .items_center()
                    .radius(t.r_row)
                    .hover_group()
                    .help(format!("Back to {ptitle}"))
                    .child(chip),
                label,
                false,
                k,
                move |s: &mut DesktopState| {
                    s.switch_to_session(pid);
                },
            ));
        } else {
            sub_line = sub_line.child(
                text("subagent of ?")
                    .key(format!("topbar-subagent-parent-unknown-{room_id}"))
                    .font(TypeScale::chrome().status.lh(15.0))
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

        // X-324: keep the 21 pt visual pill inside a 24 pt hit box so the 52 pt bar keeps its
        // look while meeting the 24x24 pt target minimum.
        let model_chip = row()
            .h(21.0)
            .px(7.0)
            .gap(4.0)
            .items_center()
            .shrink()
            .min_w(44.0)
            .max_w(160.0)
            .radius(t.r_pill)
            .fill(t.card)
            .border(1.0, t.hair)
            .group_fill(t.card_raised)
            .child(
                text(model_label)
                    .font(TypeScale::chrome().keycap)
                    .color(t.muted)
                    .truncate()
                    .fluid(),
            );
        sub_line = sub_line.child(crate::ui::overlays::QuickAnchor::Subagent(room_id).trigger(
            row()
                .shrink()
                .min_w(44.0)
                .max_w(160.0)
                .h(24.0)
                .items_center()
                .radius(t.r_pill)
                .hover_group()
                .help(format!("Change subagent model (Compare: {})", icons::mod_chord("M")))
                .child(model_chip),
            format!("{model_label}: change the subagent model"),
            k,
        ));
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
                    .child(
                        el().size(6.0, 6.0)
                            .radius(k.ext::<pp_design::DesignTokens>().radius.mark)
                            .fill(folder_color),
                    )
                    .child(
                        text(folder_name)
                            .font(TypeScale::chrome().status)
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
            // AY-16: keep the 19 pt visual chip inside a 24 pt hit box so the 52 pt bar
            // keeps its look while meeting the 24x24 pt target minimum.
            let chip = row()
                .h(19.0)
                .px(6.5)
                .gap(4.0)
                .items_center()
                .shrink()
                .min_w(44.0)
                .radius(t.r_pill)
                .fill(t.card)
                .border(1.0, t.hair)
                .group_fill(t.card_raised)
                .child(icons::svg(&icons::BRANCH, 12.0, t.muted).a11y_hidden())
                .child(
                    text(branch)
                        .font(TypeScale::chrome().keycap)
                        .color(t.muted)
                        .truncate()
                        .fluid(),
                );
            sub_line = sub_line.child(crate::ui::sheets_settings::widgets::sheet_button(
                row()
                    .key(format!("topbar-branch-{room_id}"))
                    .h(24.0)
                    .items_center()
                    .shrink_by(2.0)
                    .min_w(44.0)
                    .radius(t.r_pill)
                    .hover_group()
                    .help(format!("{branch}\nSwitch Git branch"))
                    .child(chip),
                format!("{branch}: switch the Git branch"),
                false,
                k,
                |s: &mut DesktopState| {
                    s.run_named_action("branch-picker");
                },
            ));
        }

        if room.header.worktree.is_some() {
            let cwd_owned = cwd.to_string();
            let wt_label = if compact { "wt" } else { "worktree" };
            // AY-16: keep the 19 pt visual chip inside a 24 pt hit box so the 52 pt bar
            // keeps its look while meeting the 24x24 pt target minimum.
            let chip = el()
                .h(19.0)
                .px(6.0)
                .center()
                .radius(t.r_pill)
                .fill(t.ok_soft)
                .border(1.0, t.ok.alpha(0.38))
                .group_fill(t.ok.alpha(0.22))
                .child(text(wt_label).font(TypeScale::chrome().badge).color(t.ok));
            sub_line = sub_line.child(crate::ui::sheets_settings::widgets::sheet_button(
                el().key(format!("topbar-worktree-{room_id}"))
                    .min_w(24.0)
                    .h(24.0)
                    .center()
                    .radius(t.r_pill)
                    .hover_group()
                    .help("Inspect Git worktree")
                    .child(chip),
                format!("{wt_label}: inspect the Git worktree"),
                false,
                k,
                move |s: &mut DesktopState| {
                    s.send_command(BackendCommand::LoadWorktreePreview {
                        conv_id: Some(room_id),
                        cwd: Some(cwd_owned.clone()),
                    });
                    s.open_overlay(Overlay::Worktree);
                },
            ));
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
            5.5 + text_w(&add_text, TypeScale::chrome().keycap.size, true)
        } else {
            0.0
        };
        let dels = if total_del > 0 {
            5.5 + text_w(&del_text, TypeScale::chrome().keycap.size, true)
        } else {
            0.0
        };
        let frame = 18.0 + 14.0 + 5.5;
        ChangesWidths {
            full: frame + text_w(&files_word, TypeScale::chrome().status.size, false) + adds + dels,
            count: frame + text_w(&count_text, TypeScale::chrome().keycap.size, true) + adds,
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
    let design_enabled = crate::ui::server_compat::server_feature_available(
        s,
        crate::ui::server_compat::ServerFeature::DesignStudio,
    ) && (has_extension(s, "pocket-design")
        || has_extension(s, "design")
        || design_artifacts_count > 0);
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

    if !room.agy_runs.is_empty()
        && s.app.user.role.eq_ignore_ascii_case("owner")
        && matches!(room.header.kind.as_str(), "" | "session")
        && crate::ui::server_compat::server_feature_available(
            s,
            crate::ui::server_compat::ServerFeature::Antigravity,
        )
    {
        let running = room
            .agy_runs
            .iter()
            .filter(|run| super::status_line::is_agy_run_active(run))
            .count();
        let count = (running > 0).then(|| running.to_string());
        buttons.push((
            Slot::Agy,
            IconButton {
                key: format!("topbar-agy-{room_id}"),
                glyph: &icons::PULSE,
                name: "Antigravity runs".into(),
                tooltip: "View Antigravity runs".into(),
                active: false,
                badge: count.clone().map(|text| Badge {
                    text,
                    fg: t.brand_fill_ink,
                    bg: t.brand_fill,
                    border: t.brand_fill,
                }),
                dot: None,
            },
        ));
        more_rows.push(MoreRow {
            slot: Slot::Agy,
            glyph: &icons::PULSE,
            name: "Antigravity runs".into(),
            note: count,
            active: false,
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

    // 4. Peeks: only when the server sends them (`server.peeks`, web `PeeksButton`).
    if s.supports_peeks() {
        let peeks_active = s.peeks_enabled;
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
    }

    // 5. Subagents live pill: only while a subagent runs or waits (never the history).
    let (active_subagents, waiting_subagents) = active_room_subagent_counts(room);
    let subagents_bar_open = s
        .team_bar_open
        .get(&room_id)
        .copied()
        .unwrap_or(waiting_subagents > 0);
    let subagents_w = if active_subagents > 0 {
        let mut w = 16.0
            + 14.0
            + 5.0
            + text_w(
                &active_subagents.to_string(),
                TypeScale::chrome().keycap.size,
                true,
            );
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

    let count = (!room.artifacts.is_empty()).then(|| room.artifacts.len().to_string());
    buttons.push((
        Slot::Artifacts,
        IconButton {
            key: format!("topbar-artifacts-{room_id}"),
            glyph: &icons::ARTIFACT,
            name: "Artifacts".into(),
            tooltip: "View artifacts".into(),
            active: false,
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
        slot: Slot::Artifacts,
        glyph: &icons::ARTIFACT,
        name: "Artifacts".into(),
        note: count,
        active: false,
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
                fg: t.brand_fill_ink,
                bg: t.brand_fill,
                border: t.brand_fill.alpha(0.6),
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

    // Resolve preferences before measuring. Hidden actions must never reappear in More.
    let items: Vec<_> = super::layout_slots::Group::Topbar
        .visible(s)
        .filter_map(|item| {
            if item.id == Slot::Subagents.layout_id() {
                return subagents_w.map(|w| (Slot::Subagents, w));
            }
            buttons
                .iter()
                .find(|(slot, _)| slot.layout_id() == item.id)
                .map(|(slot, button)| (*slot, button.width()))
        })
        .collect();

    let pip_board = s.is_pip_board_open();
    let menu_w = 16.0
        + 15.0
        + 5.0
        + text_w("Menu", 13.0, false)
        + if pip_board { 28.0 + RIGHT_GAP } else { 0.0 };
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
                    k,
                    &t,
                    room_id,
                )
            }
            Slot::Subagents => render_subagents_pill(
                room_id,
                active_subagents,
                waiting_subagents,
                subagents_bar_open,
                k,
                &t,
            ),
            _ => {
                let pos = buttons
                    .iter()
                    .position(|(s, _)| *s == slot)
                    .expect("every slot but Subagents is a button");
                let btn = buttons.remove(pos).1;
                btn.render(k, &t, move |s: &mut DesktopState| {
                    press_slot(s, slot, room_id)
                })
            }
        };
        right = right.child(node);
    }

    // The "More" button and its menu hold the buttons that do not fit.
    let more_anchor = (!fit.hidden.is_empty())
        .then(|| {
            s.topbar_more_menu
                .as_ref()
                .filter(|m| m.room_id == room_id)
                .map(|m| m.anchor_key.as_str())
        })
        .flatten();
    let more_open = more_anchor.is_some();
    let mut more_menu = None;
    if !fit.hidden.is_empty() {
        let more_key = format!("topbar-more-{room_id}");
        let more_key_click = more_key.clone();
        let mut hidden_rows: Vec<MoreRow> = more_rows
            .into_iter()
            .filter(|r| fit.hidden.contains(&r.slot))
            .collect();
        hidden_rows.sort_by_key(|row| fit.hidden.iter().position(|slot| *slot == row.slot));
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
            .render(k, &t, move |s: &mut DesktopState| {
                let open = s
                    .topbar_more_menu
                    .as_ref()
                    .is_some_and(|m| m.room_id == room_id);
                s.topbar_more_menu = (!open).then(|| TopbarMoreMenu {
                    room_id,
                    anchor_key: more_key_click.clone(),
                });
            }),
        );
        if let Some(anchor) = more_anchor {
            let anchor = if anchor.is_empty() {
                more_key.as_str()
            } else {
                anchor
            };
            let fallback_to_composer = !s.workspace_had_focus && s.app.active_session.is_some();
            more_menu = Some(render_more_menu(
                hidden_rows,
                room_id,
                anchor,
                fallback_to_composer,
                k,
                &t,
            ));
        }
    }

    // Menu: always the last button, always in the bar.
    let menu_btn = crate::ui::sheets_settings::widgets::sheet_button(
        row()
            .key(format!("topbar-menu-{room_id}"))
            .h(28.0)
            .px(8.0)
            .gap(5.0)
            .center()
            .radius(t.r_control)
            .fill(Color::TRANSPARENT)
            .hover_fill(t.card_raised)
            .help("Session & App Menu (Settings, Extensions, Memory, Schedules, Providers)")
            .child(icons::svg(&icons::MENU, 15.0, t.muted).a11y_hidden())
            .child(text("Menu").font(k.ty.small_medium).color(t.text)),
        "Menu",
        false,
        k,
        |s: &mut DesktopState| s.run_named_action("session-menu"),
    );

    right = right.child(menu_btn);

    // PiP opened as a board (Appearance → PiP → Board): its × closes it, returning to the prior
    // session (`web/app.js` `core:pip-close`).
    if pip_board {
        let close_pip_btn = crate::ui::sheets_settings::widgets::sheet_button(
            row()
                .key(format!("topbar-pip-close-{room_id}"))
                .size(28.0, 28.0)
                .center()
                .radius(t.r_control)
                .fill(Color::TRANSPARENT)
                .hover_fill(t.card_raised)
                .help("Close PiP")
                .child(icons::svg(&icons::CLOSE, 15.0, t.muted).a11y_hidden()),
            "Close PiP",
            false,
            k,
            |s: &mut DesktopState| s.close_pip(),
        );
        right = right.child(close_pip_btn);
    }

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
    k: &Kit,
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
        .radius(t.r_control)
        .fill(if active { t.brand_soft } else { t.card })
        .border(1.0, if active { t.brand.alpha(0.38) } else { t.hair })
        .hover_fill(if active {
            t.brand.alpha(0.22)
        } else {
            t.card_raised
        })
        .help(btn.tooltip)
        .child(
            icons::svg(
                &icons::DIFF,
                14.0,
                if active { t.brand } else { t.muted },
            )
            .a11y_hidden(),
        );

    pill = pill.child(if look == ChangesLook::Full {
        text(files_word.to_string())
            .font(TypeScale::chrome().status)
            .color(if active { t.brand } else { t.text })
    } else {
        text(count)
            .font(TypeScale::chrome().keycap)
            .color(if active { t.brand } else { t.text })
    });

    if let Some(add) = add {
        pill = pill.child(
            text(add.to_string())
                .font(TypeScale::chrome().keycap)
                .color(t.ok)
                .a11y_hidden(),
        );
    }
    if let Some(del) = del {
        pill = pill.child(
            text(del.to_string())
                .font(TypeScale::chrome().keycap)
                .color(t.err)
                .a11y_hidden(),
        );
    }

    crate::ui::sheets_settings::widgets::sheet_button(
        pill,
        btn.name,
        false,
        k,
        move |s: &mut DesktopState| press_slot(s, Slot::Changes, room_id),
    )
}

/// The live subagents pill: how many run, and how many wait for an answer.
fn render_subagents_pill(
    room_id: ConversationId,
    active: usize,
    waiting: usize,
    bar_open: bool,
    k: &Kit,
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
        .radius(t.r_control)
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
        .help("Toggle active subagents bar")
        .child(icons::svg(&icons::CPU, 14.0, accent).a11y_hidden())
        .child(
            text(active.to_string())
                .font(TypeScale::chrome().keycap.lh(13.0))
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
                        .font(TypeScale::chrome().badge.mono())
                        .color(t.ink_on(t.warn)),
                ),
        );
    }

    crate::ui::sheets_settings::widgets::sheet_button(
        pill,
        name,
        false,
        k,
        move |s: &mut DesktopState| press_slot(s, Slot::Subagents, room_id),
    )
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
        return el();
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

        let lead_unread = lead_sess.is_some_and(|x| pp_state::Priority::new(&s.app).unread(x));
        let lead_name = if lead_unread {
            format!("Lead {lead_title}, unread")
        } else {
            format!("Lead {lead_title}")
        };

        let mut lead_btn = row()
            .key(format!("linked-lead-btn-{pid}"))
            .h(24.0)
            .min_w(24.0)
            .px(7.0)
            .gap(5.0)
            .items_center()
            .radius(t.r_row)
            .fill(Color::TRANSPARENT)
            .hover_fill(t.card_raised)
            .help(format!("Jump to lead session: {lead_title}"))
            .child(icons::svg(&icons::FORK, 13.0, t.muted).a11y_hidden())
            .child(text("Lead").font(k.ty.small).color(t.muted))
            .child(
                text(lead_title)
                    .font(k.ty.small_medium)
                    .color(t.text)
                    .truncate()
                    .max_w(220.0),
            );

        if lead_unread {
            lead_btn = lead_btn.child(
                el().size(6.0, 6.0)
                    .radius(t.r_pill)
                    .fill(t.brand)
                    .a11y_hidden(),
            );
        }

        bar = bar.child(crate::ui::sheets_settings::widgets::sheet_button(
            lead_btn,
            lead_name,
            false,
            k,
            move |s: &mut DesktopState| {
                s.switch_to_session(pid);
            },
        ));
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
        let mut kids_name = label.clone();
        if att.waiting > 0 {
            kids_name.push_str(&format!(", {} waiting", att.waiting));
        }
        if att.failed > 0 {
            kids_name.push_str(&format!(", {} failed", att.failed));
        }

        let mut kids_btn = row()
            .key(format!("linked-kids-btn-{room_id}"))
            .h(24.0)
            .min_w(24.0)
            .px(7.0)
            .gap(5.5)
            .items_center()
            .radius(t.r_row)
            .fill(Color::TRANSPARENT)
            .hover_fill(t.card_raised)
            .help("Open Linked Sessions Family Explorer")
            .child(icons::svg(&icons::FORK, 13.0, t.muted).a11y_hidden())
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
                    .a11y_hidden()
                    .child(
                        text(format!("{} waiting", att.waiting))
                            .font(TypeScale::chrome().badge.mono())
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
                    .a11y_hidden()
                    .child(
                        text(format!("{} failed", att.failed))
                            .font(TypeScale::chrome().badge.mono())
                            .color(t.err),
                    ),
            );
        }

        kids_btn = kids_btn.child(icons::svg(&icons::CHEVRON_RIGHT, 12.0, t.muted).a11y_hidden());

        bar = bar.child(crate::ui::sheets_settings::widgets::sheet_button(
            kids_btn,
            kids_name,
            false,
            k,
            move |s: &mut DesktopState| {
                s.open_workspace_board(WorkspaceBoard::Family {
                    root_id: room_id,
                    filter: default_filter.clone(),
                    page: 0,
                });
            },
        ));
    }

    bar = bar.child(el().grow(1.0));

    let has_subagents_or_workers = subagent_count > 0
        || active_kids > 0
        || !s.app.subagents_board.is_empty();
    if has_subagents_or_workers {
        let board_name = if subagent_count > 0 {
            format!("Subagents ({subagent_count})")
        } else {
            "Subagents board".to_string()
        };
        let mut board_pill = row()
            .key(format!("linked-subagents-board-{room_id}"))
            .h(24.0)
            .min_w(24.0)
            .px(8.0)
            .gap(5.0)
            .items_center()
            .radius(t.r_pill)
            .fill(t.card.alpha(0.70))
            .border(1.0, t.hair)
            .hover_fill(t.card_raised)
            .help("Open workspace-wide Subagents Board")
            .child(icons::svg(&icons::LAYERS, 12.5, t.muted).a11y_hidden())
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
                    .a11y_hidden()
                    .child(
                        text(subagent_count.to_string())
                            .font(TypeScale::chrome().badge.mono())
                            .color(t.faint),
                    ),
            );
        }

        board_pill =
            board_pill.child(icons::svg(&icons::ARROW_UP_RIGHT, 11.5, t.faint).a11y_hidden());
        bar = bar.child(crate::ui::sheets_settings::widgets::sheet_button(
            board_pill,
            board_name,
            false,
            k,
            |s: &mut DesktopState| {
                s.open_workspace_board(WorkspaceBoard::Subagents);
            },
        ));
    }

    bar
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
        assert!(fit.hidden.contains(&Slot::Tags) && fit.hidden.contains(&Slot::Find));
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
                let hidden = !has(&rt, "topbar-tags-101");
                assert_eq!(
                    has(&rt, "topbar-more-101"),
                    hidden,
                    "{label} {width}: More shows exactly when a button is hidden"
                );
            }
        }
    }

    #[test]
    fn p032_peeks_button_hidden_when_server_does_not_send_peeks() {
        let mut st = busy_state();
        st.app.server_meta.peeks = false;
        let rt = bar_runtime(st, 1600.0);
        assert!(!has(&rt, "topbar-peeks-101"));
        let mut rt = bar_runtime(busy_state(), 1600.0);
        assert!(has(&rt, "topbar-peeks-101"));
        rt.click("topbar-peeks-101");
        rt.frame(1.0);
        assert!(rt.state.peeks_enabled);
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
            "topbar-menu-101",
        ] {
            assert!(has(&rt, key), "{key} must show at 1600 pt");
        }
        assert!(!has(&rt, "topbar-more-101"));
    }

    #[test]
    fn layout_slots_topbar_custom_order_and_visibility_reach_more() {
        for width in [1600.0, 360.0] {
            let mut st = busy_state();
            st.app.topbar_layout.order =
                ["desktop:find", "core:menu", "core:files", "desktop:find"]
                    .map(str::to_string)
                    .to_vec();
            st.app.topbar_layout.hidden = ["core:browser".into(), "core:menu".into()].into();
            let mut rt = bar_runtime(st, width);
            assert!(has(&rt, "topbar-menu-101"));
            assert!(!has(&rt, "topbar-browser-101"));
            assert_no_horizontal_overflow(&rt, "topbar-101", "custom top bar");
            if width > 1000.0 {
                assert!(has(&rt, "topbar-artifacts-101"));
                assert!(rect_of(&rt, "topbar-find-101")[0] < rect_of(&rt, "topbar-files-101")[0]);
            } else {
                rt.click("topbar-more-101");
                rt.frame(2.0);
                rt.frame(2.5);
                assert!(!has(&rt, "topbar-more-item-browser-101"));
                let find = rect_of(&rt, "topbar-more-item-find-101");
                let files = rect_of(&rt, "topbar-more-item-files-101");
                assert!(find[1] < files[1]);
            }
        }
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
        assert!(has(&rt, "topbar-more-item-tags-101"));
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

    fn key_press(rt: &mut rune::Runtime<DesktopState>, key: rune::Key, clock: &mut f64) {
        rt.key(rune::KeyEvent {
            key,
            mods: rune::Mods::NONE,
        });
        *clock += 0.1;
        rt.frame(*clock);
        *clock += 0.1;
        rt.frame(*clock);
    }

    #[inline(never)]
    fn full_root_topbar_runtime(width: f32, height: f32) -> rune::Runtime<DesktopState> {
        let mut rt = rune::Runtime::new(
            busy_state(),
            crate::ui::render_root,
            (width, height),
            rune::Env::new(true, 1.0),
        );
        for step in 0..4 {
            rt.frame(step as f64 * 0.5);
        }
        rt
    }

    #[inline(never)]
    fn fresh_root_has_more_menu_open() -> bool {
        let rt = full_root_topbar_runtime(900.0, 700.0);
        has(&rt, "topbar-more-menu-101")
    }

    #[test]
    fn t26_x188_topbar_menu_button_is_focusable_and_return_opens_menu() {
        let mut rt = full_root_topbar_runtime(1280.0, 800.0);
        let menu_el = rt
            .elements()
            .into_iter()
            .find(|e| !e.exiting && e.key.as_deref() == Some("topbar-menu-101"))
            .expect("topbar-menu-101 must render");
        assert_eq!(menu_el.role, "button", "X-188: topbar menu button role");
        assert!(
            menu_el.focusable,
            "X-188: topbar-menu-101 must be focusable"
        );
        assert_eq!(
            menu_el
                .accessible_name
                .as_deref()
                .or(menu_el.label.as_deref()),
            Some("Menu"),
            "X-188: topbar-menu-101 must keep accessible name Menu"
        );

        let mut clock = 2.0;
        let mut reached = false;
        for _ in 0..200 {
            key_press(&mut rt, rune::Key::Tab, &mut clock);
            if rt.presented_focus_key() == Some("topbar-menu-101") {
                reached = true;
                break;
            }
        }
        assert!(reached, "X-188: Tab must reach topbar-menu-101");

        key_press(&mut rt, rune::Key::Enter, &mut clock);
        assert_eq!(
            rt.state.app.active_modal,
            Some(pp_state::ActiveModal::SessionMenu),
            "X-188: Return on topbar-menu-101 must open SessionMenu"
        );

        key_press(&mut rt, rune::Key::Escape, &mut clock);
        assert_eq!(
            rt.state.app.active_modal, None,
            "X-188: Escape must close SessionMenu"
        );
        assert_eq!(
            rt.presented_focus_key(),
            Some("topbar-menu-101"),
            "X-188: closing SessionMenu with Escape must restore focus to topbar-menu-101"
        );

        key_press(&mut rt, rune::Key::Text(" ".into()), &mut clock);
        assert_eq!(
            rt.state.app.active_modal,
            Some(pp_state::ActiveModal::SessionMenu),
            "X-188: Space on topbar-menu-101 must open SessionMenu"
        );
    }

    #[test]
    fn t26_x26_more_menu_state_survives_a_redraw_without_thread_local() {
        let mut rt = full_root_topbar_runtime(900.0, 700.0);
        assert!(has(&rt, "topbar-more-101"), "narrow bar must show More");
        assert!(!has(&rt, "topbar-more-menu-101"), "More starts closed");

        rt.click("topbar-more-101");
        for step in 4..8 {
            rt.frame(step as f64 * 0.5);
        }
        assert!(
            has(&rt, "topbar-more-menu-101"),
            "clicking More must open topbar-more-menu-101"
        );
        assert_eq!(
            rt.state.topbar_more_menu,
            Some(TopbarMoreMenu {
                room_id: 101,
                anchor_key: "topbar-more-101".into(),
            }),
            "X-26: More-menu open state and anchor must be stored in DesktopState"
        );

        assert!(
            !fresh_root_has_more_menu_open(),
            "X-26: More-menu open state must live in DesktopState, not a thread_local shared across runtimes"
        );

        // Force a topbar redraw by mutating unrelated session state and advancing frames.
        rt.update(|s, _| {
            s.app.sessions_rev = s.app.sessions_rev.wrapping_add(1);
        });
        for step in 8..12 {
            rt.frame(step as f64 * 0.5);
        }
        assert!(
            has(&rt, "topbar-more-menu-101"),
            "X-26: More-menu open state must survive a redraw"
        );
        assert_eq!(
            rt.state.topbar_more_menu,
            Some(TopbarMoreMenu {
                room_id: 101,
                anchor_key: "topbar-more-101".into(),
            })
        );

        // Escape dismisses the modal More menu.
        let mut clock = 6.0;
        key_press(&mut rt, rune::Key::Escape, &mut clock);
        assert!(
            !has(&rt, "topbar-more-menu-101"),
            "X-26: Escape must close the More menu"
        );
        assert_eq!(rt.state.topbar_more_menu, None);
    }
}

#[cfg(test)]
mod t101_tests {
    use super::*;
    use crate::text_flow::check::assert_no_horizontal_overflow;
    use crate::theme_kit::build_kit_cached_for_state;
    use pp_protocol::types::{
        BranchStatus, LiveLimit, MissingEvent, ParentRef, PlanState, ServerEvent, SessionListItem,
        SessionWorktree, SubagentSummary,
    };
    use pp_state::{ActiveModal, SeenClock};
    use rune::{A11yAuditRule, Color, Env, Key, KeyEvent, Mods, PaintCommand, Runtime};

    const NOW: u64 = 1_800_000_000_000;

    fn has(rt: &Runtime<DesktopState>, key: &str) -> bool {
        rt.elements()
            .iter()
            .any(|e| !e.exiting && e.key.as_deref() == Some(key))
    }

    fn live(rt: &Runtime<DesktopState>, key: &str) -> Option<rune::ElementInfo> {
        rt.elements()
            .into_iter()
            .find(|e| !e.exiting && e.key.as_deref() == Some(key))
    }

    fn key_press(rt: &mut Runtime<DesktopState>, key: Key, clock: &mut f64) {
        rt.key(KeyEvent {
            key,
            mods: Mods::NONE,
        });
        for _ in 0..4 {
            *clock += 0.25;
            rt.frame(*clock);
        }
    }

    fn tab_to(rt: &mut Runtime<DesktopState>, target: &str, clock: &mut f64) -> bool {
        for _ in 0..250 {
            key_press(rt, Key::Tab, clock);
            if rt.presented_focus_key() == Some(target) {
                return true;
            }
        }
        false
    }

    fn connected_chat_state() -> DesktopState {
        let mut st = DesktopState::new_with_demo(None, None, true);
        st.apply_scene("chat");
        st.app.demo_mode = false;
        st.app.server_url = "https://pocket.example.test".into();
        st.app.connection = pp_state::ConnectionStatus::Connected {
            url: st.app.server_url.clone(),
        };
        st.app.user.id = "u-me".into();
        st.app.user.role = "owner".into();
        st
    }

    fn rich_session_state() -> DesktopState {
        let mut st = connected_chat_state();
        st.app
            .session_tags
            .insert(101, vec!["polish".into(), "a11y".into()]);
        let room = st.app.rooms.get_mut(&101).expect("demo room 101");
        room.header.title = "Topbar Keyboard Audit".into();
        room.plan = Some(PlanState {
            on: true,
            by: Some("u-me".into()),
            at: Some(NOW - 1_000),
        });
        room.branch = Some(BranchStatus::Branch {
            branch: "feat/topbar-a11y".into(),
        });
        room.header.worktree = Some(SessionWorktree {
            path: Some("/work/wt/topbar".into()),
            branch: "feat/topbar-a11y".into(),
            source: "/work/repo".into(),
        });
        room.changes = Some(
            serde_json::from_value(serde_json::json!({
                "files": [
                    { "path": "src/a.rs", "kind": "M", "added": 12, "removed": 4 },
                    { "path": "src/b.rs", "kind": "A", "added": 30 },
                ]
            }))
            .expect("changes fixture"),
        );
        room.subagents.clear();
        room.subagents.push(SubagentSummary {
            conversation_id: 900,
            name: "worker-1".into(),
            busy: true,
            waiting: Some(false),
            ..Default::default()
        });
        room.subagents.push(SubagentSummary {
            conversation_id: 901,
            name: "worker-2".into(),
            busy: true,
            waiting: Some(true),
            ..Default::default()
        });
        st
    }

    fn rich_subagent_state() -> DesktopState {
        let mut st = connected_chat_state();
        let room = st.app.rooms.get_mut(&101).expect("demo room 101");
        room.header.kind = "subagent".into();
        room.header.title = "topbar-worker".into();
        room.header.parent = Some(ParentRef {
            id: 7,
            title: "Parent Session".into(),
        });
        room.agent.model_name = Some("Claude Sonnet".into());
        st
    }

    #[inline(never)]
    fn root_runtime(st: DesktopState, view: (f32, f32)) -> Runtime<DesktopState> {
        let mut rt = Runtime::new(st, crate::ui::render_root, view, Env::new(true, 1.0));
        for step in 0..4 {
            rt.frame(step as f64 * 0.5);
        }
        rt
    }

    fn assert_topbar_audit_clean(rt: &Runtime<DesktopState>, label: &str) {
        let bad: Vec<String> = rt
            .a11y_audit()
            .into_iter()
            .filter(|i| i.key.as_deref().is_some_and(|k| k.starts_with("topbar-")))
            .filter(|i| {
                matches!(
                    i.rule,
                    A11yAuditRule::UnnamedControl
                        | A11yAuditRule::FocusRoleMismatch
                        | A11yAuditRule::LabelInNameMismatch
                )
            })
            .map(|i| format!("{i:?}"))
            .collect();
        assert!(bad.is_empty(), "X-232 ({label}): topbar a11y audit: {bad:#?}");
    }

    #[inline(never)]
    fn check_session_topbar_controls() {
        let mut rt = root_runtime(rich_session_state(), (1600.0, 800.0));
        assert_topbar_audit_clean(&rt, "session-1600");

        let table: &[(&str, &str, &str)] = &[
            ("topbar-title-btn-101", "button", "Topbar Keyboard Audit: session actions"),
            ("topbar-plan-101", "button", "Plan mode on: turn it off"),
            ("topbar-branch-101", "button", "feat/topbar-a11y: switch the Git branch"),
            ("topbar-worktree-101", "button", "worktree: inspect the Git worktree"),
            ("topbar-changes-101", "button", "2 files changed +42 -4: Changes panel"),
            (
                "topbar-subagents-live-101",
                "button",
                "2 subagents running, 1 waiting: hide the subagents bar",
            ),
        ];

        for &(key, want_role, want_name) in table {
            let info = live(&rt, key)
                .unwrap_or_else(|| panic!("X-232: expected `{key}` to render in session topbar"));
            assert_eq!(info.role, want_role, "X-232: `{key}` role");
            assert!(info.focusable, "X-232: `{key}` must be focusable (Tab stop)");
            assert_eq!(
                info.accessible_name.as_deref().or(info.label.as_deref()),
                Some(want_name),
                "X-232: `{key}` must keep its accessible name"
            );
        }

        // Tab to each control in the table and verify Return opens SessionActions from the title
        // button and Escape returns focus to it.
        let mut clock = 2.0;
        for &(key, _, _) in table {
            rt.update(|_, tx| tx.blur());
            clock += 0.25;
            rt.frame(clock);
            assert!(
                tab_to(&mut rt, key, &mut clock),
                "X-232: Tab must reach `{key}`; focus = {:?}",
                rt.presented_focus_key()
            );
        }

        rt.update(|_, tx| tx.blur());
        clock += 0.25;
        rt.frame(clock);
        assert!(tab_to(&mut rt, "topbar-title-btn-101", &mut clock));
        key_press(&mut rt, Key::Enter, &mut clock);
        assert_eq!(
            rt.state.overlay,
            Some(Overlay::SessionActions { session_id: 101 }),
            "X-232: Return on topbar-title-btn-101 must open SessionActions"
        );
        key_press(&mut rt, Key::Escape, &mut clock);
        assert_eq!(rt.state.overlay, None);
        assert_eq!(
            rt.presented_focus_key(),
            Some("topbar-title-btn-101"),
            "X-232: Escape from SessionActions must return focus to topbar-title-btn-101"
        );
    }

    #[inline(never)]
    fn check_subagent_topbar_controls() {
        let mut rt = root_runtime(rich_subagent_state(), (1600.0, 800.0));
        assert_topbar_audit_clean(&rt, "subagent-1600");

        let table: &[(&str, &str, &str)] = &[
            (
                "topbar-subagent-parent-7",
                "button",
                "subagent of Parent Session: go back to it",
            ),
            (
                "topbar-subagent-model-101",
                "button",
                "Claude Sonnet: change the subagent model",
            ),
        ];

        for &(key, want_role, want_name) in table {
            let info = live(&rt, key)
                .unwrap_or_else(|| panic!("X-232: expected `{key}` to render in subagent topbar"));
            assert_eq!(info.role, want_role, "X-232: `{key}` role");
            assert!(info.focusable, "X-232: `{key}` must be focusable (Tab stop)");
            assert_eq!(
                info.accessible_name.as_deref().or(info.label.as_deref()),
                Some(want_name),
                "X-232: `{key}` must keep its accessible name"
            );
        }

        let mut clock = 2.0;
        for &(key, _, _) in table {
            rt.update(|_, tx| tx.blur());
            clock += 0.25;
            rt.frame(clock);
            assert!(
                tab_to(&mut rt, key, &mut clock),
                "X-232: Tab must reach `{key}`; focus = {:?}",
                rt.presented_focus_key()
            );
        }

        // Return on subagent model button opens ModelPicker, Escape returns focus to it.
        key_press(&mut rt, Key::Enter, &mut clock);
        assert_eq!(
            rt.state.app.active_modal,
            Some(ActiveModal::ModelPicker),
            "X-232: Return on topbar-subagent-model-101 must open ModelPicker"
        );
        key_press(&mut rt, Key::Escape, &mut clock);
        assert_eq!(rt.state.app.active_modal, None);
        assert_eq!(
            rt.presented_focus_key(),
            Some("topbar-subagent-model-101"),
            "X-232: Escape from ModelPicker must return focus to topbar-subagent-model-101"
        );
    }

    #[inline(never)]
    fn check_more_menu_item_controls() {
        let mut st = rich_session_state();
        st.open_inspector(InspectorTab::Changes);
        let mut rt = root_runtime(st, (1280.0, 800.0));
        assert!(has(&rt, "topbar-more-101"), "narrow bar must show More");

        let mut clock = 2.0;
        rt.click("topbar-more-101");
        for _ in 0..4 {
            clock += 0.25;
            rt.frame(clock);
        }
        assert!(has(&rt, "topbar-more-menu-101"), "More menu must open");
        assert_topbar_audit_clean(&rt, "more-menu-open");

        let table: &[(&str, &str)] = &[
            ("topbar-more-item-tags-101", "Edit session tags"),
            ("topbar-more-item-files-101", "Files"),
        ];

        for &(key, want_name) in table {
            let info = live(&rt, key)
                .unwrap_or_else(|| panic!("X-232: expected `{key}` in More menu"));
            assert!(info.focusable, "X-232: `{key}` must be focusable (Tab stop)");
            assert_eq!(
                info.accessible_name.as_deref().or(info.label.as_deref()),
                Some(want_name),
                "X-232: `{key}` must keep its accessible name"
            );
        }

        // Tab inside the More menu must reach topbar-more-item-files-101 and Return activates it.
        assert!(
            tab_to(&mut rt, "topbar-more-item-files-101", &mut clock),
            "X-232: Tab must reach topbar-more-item-files-101; focus = {:?}",
            rt.presented_focus_key()
        );
        key_press(&mut rt, Key::Enter, &mut clock);
        assert_eq!(
            rt.state.app.inspector,
            InspectorTab::Files,
            "X-232: Return on topbar-more-item-files-101 must open Files inspector"
        );
        assert!(!has(&rt, "topbar-more-menu-101"));
    }

    #[test]
    fn t101_x232_topbar_controls_are_tab_stops() {
        check_session_topbar_controls();
        check_subagent_topbar_controls();
        check_more_menu_item_controls();
    }

    // ── X-240: room_status_dot uses SessionMark ────────────────────────────────────────────────

    fn color_close(a: Color, b: Color) -> bool {
        (a.r - b.r).abs() < 0.02
            && (a.g - b.g).abs() < 0.02
            && (a.b - b.b).abs() < 0.02
            && (a.a - b.a).abs() < 0.02
    }

    fn is_descendant_of(all: &[rune::ElementInfo], mut idx: usize, anc: usize) -> bool {
        if idx == anc {
            return true;
        }
        while let Some(p) = all[idx].parent {
            if p == anc {
                return true;
            }
            idx = p;
        }
        false
    }

    fn dot_paints(rt: &mut Runtime<DesktopState>, room_id: ConversationId) -> (Vec<Color>, Vec<Color>) {
        let all = rt.elements();
        let line_key = format!("topbar-title-line-{room_id}");
        let line_idx = all
            .iter()
            .position(|e| !e.exiting && e.key.as_deref() == Some(line_key.as_str()))
            .unwrap_or_else(|| panic!("expected `{line_key}`"));
        let dot_idx = all
            .iter()
            .enumerate()
            .find(|(_, e)| !e.exiting && e.parent == Some(line_idx))
            .map(|(i, _)| i)
            .expect("title line must have status dot as first child");

        let snap = rt.frame_snapshot(2.0);
        let mut fills = Vec::new();
        let mut borders = Vec::new();
        for cmd in &snap.snapshot.commands {
            match cmd {
                PaintCommand::Fill {
                    element_index: Some(idx),
                    color,
                    ..
                } if *idx < all.len()
                    && !all[*idx].exiting
                    && is_descendant_of(&all, *idx, dot_idx)
                    && color.a > 0.01 =>
                {
                    fills.push(*color);
                }
                PaintCommand::Border {
                    element_index: Some(idx),
                    color,
                    widths,
                    ..
                } if *idx < all.len()
                    && !all[*idx].exiting
                    && is_descendant_of(&all, *idx, dot_idx)
                    && color.a > 0.01
                    && widths.iter().any(|w| *w > 0.0) =>
                {
                    borders.push(*color);
                }
                _ => {}
            }
        }
        (fills, borders)
    }

    fn make_mark_state(
        sess_item: SessionListItem,
        seen_at: Option<u64>,
        live_limit: bool,
    ) -> (DesktopState, PocketTokens) {
        let mut st = connected_chat_state();
        let id = sess_item.id;
        st.app.sessions = vec![sess_item];
        st.app.active_session = Some(id);
        let mut room = RoomState::default();
        room.header.id = id;
        room.header.title = "Mark test".into();
        room.header.cwd = "/work/pocket-app".into();
        if live_limit {
            room.live.limit = Some(LiveLimit {
                provider: "anthropic".into(),
                model_id: None,
                kind: "rate".into(),
                until: NOW + 60_000,
                reset_at: None,
                reason: String::new(),
                tries: 1,
                probing: false,
            });
        }
        st.app.rooms.insert(id, room);
        st.app.seen_at.clear();
        if let Some(ts) = seen_at {
            st.app.seen_at.insert(id, ts);
        }
        st.app.seen_clock = SeenClock {
            since: Some(NOW - 40_000),
            offset_ms: Some(NOW as i64 - pp_state::priority::local_now_ms() as i64),
            ..SeenClock::default()
        };
        st.app.sessions_rev = st.app.sessions_rev.wrapping_add(1);
        let tokens = *build_kit_cached_for_state(&st).ext::<PocketTokens>();
        (st, tokens)
    }

    #[inline(never)]
    fn inspect_room_dot(
        sess_item: SessionListItem,
        seen_at: Option<u64>,
        live_limit: bool,
    ) -> (Vec<Color>, Vec<Color>, PocketTokens) {
        let id = sess_item.id;
        let (st, tokens) = make_mark_state(sess_item, seen_at, live_limit);
        let mut rt = root_runtime(st, (1280.0, 800.0));
        let (fills, borders) = dot_paints(&mut rt, id);
        (fills, borders, tokens)
    }

    #[test]
    fn t101_x240_limited_dot_is_not_error() {
        // 1. Session-list limited: warn hollow ring + dot, never red error.
        let limited_sess = SessionListItem {
            id: 701,
            title: Some("Rate limited".into()),
            cwd: "/work/pocket-app".into(),
            updated_at: NOW - 1_000,
            limited: Some(NOW + 60_000),
            ..SessionListItem::default()
        };
        let (fills, borders, t) = inspect_room_dot(limited_sess, Some(NOW - 1_000), false);
        assert!(
            !fills
                .iter()
                .chain(borders.iter())
                .any(|c| color_close(*c, t.err) || color_close(*c, t.err_soft)),
            "X-240: limited session dot must not paint error color; fills={fills:?} borders={borders:?}"
        );
        assert!(
            borders.iter().any(|c| color_close(*c, t.warn))
                && fills.iter().any(|c| color_close(*c, t.warn))
                && !fills.iter().any(|c| color_close(*c, t.warn_soft)),
            "X-240: limited session dot must paint SessionMark::Limited (warn ring + dot); fills={fills:?} borders={borders:?}"
        );

        // 2. Live room.live.limit without session.limited: also warn Limited, never red error.
        let live_limited = SessionListItem {
            id: 702,
            title: Some("Live limited".into()),
            cwd: "/work/pocket-app".into(),
            updated_at: NOW - 1_000,
            ..SessionListItem::default()
        };
        let (fills, borders, t) = inspect_room_dot(live_limited, Some(NOW - 1_000), true);
        assert!(
            !fills
                .iter()
                .chain(borders.iter())
                .any(|c| color_close(*c, t.err) || color_close(*c, t.err_soft)),
            "X-240: room.live.limit dot must not paint error color; fills={fills:?} borders={borders:?}"
        );
        assert!(
            borders.iter().any(|c| color_close(*c, t.warn)),
            "X-240: room.live.limit dot must paint SessionMark::Limited warn border; fills={fills:?} borders={borders:?}"
        );

        // 3. Seen failed run: hollow FailedSeen border, NOT solid red error fill.
        let seen_failed = SessionListItem {
            id: 703,
            title: Some("Seen failed".into()),
            cwd: "/work/pocket-app".into(),
            updated_at: NOW - 10_000,
            failed: Some(true),
            ended_at: Some(NOW - 10_000),
            ..SessionListItem::default()
        };
        let (fills, borders, t) = inspect_room_dot(seen_failed, Some(NOW - 5_000), false);
        assert!(
            !fills
                .iter()
                .any(|c| color_close(*c, t.err) || color_close(*c, t.err_soft)),
            "X-240: seen failed dot must not paint solid error fill; fills={fills:?} borders={borders:?}"
        );
        assert!(
            borders.iter().any(|c| color_close(*c, t.err.alpha(0.65))),
            "X-240: seen failed dot must paint hollow FailedSeen border; fills={fills:?} borders={borders:?}"
        );

        // 4. Unseen failed run: solid red Failed dot.
        let unseen_failed = SessionListItem {
            id: 704,
            title: Some("Unseen failed".into()),
            cwd: "/work/pocket-app".into(),
            updated_at: NOW - 5_000,
            failed: Some(true),
            ended_at: Some(NOW - 5_000),
            ..SessionListItem::default()
        };
        let (fills, _borders, t) = inspect_room_dot(unseen_failed, Some(NOW - 10_000), false);
        assert!(
            fills.iter().any(|c| color_close(*c, t.err)),
            "X-240: unseen failed dot must paint solid error fill; fills={fills:?}"
        );
    }

    // ── X-245: removed session shows "Not found" and hides composer ────────────────────────────

    fn subtree_texts(rt: &Runtime<DesktopState>, ancestor_key: &str) -> Vec<String> {
        let all = rt.elements();
        let Some(anc) = all
            .iter()
            .position(|e| !e.exiting && e.key.as_deref() == Some(ancestor_key))
        else {
            return Vec::new();
        };
        all.iter()
            .enumerate()
            .filter(|(i, e)| !e.exiting && is_descendant_of(&all, *i, anc))
            .filter_map(|(_, e)| e.text.clone())
            .collect()
    }

    #[inline(never)]
    fn check_removed_session_from_untitled() {
        let mut st = connected_chat_state();
        let room = st.app.rooms.get_mut(&101).expect("demo room 101");
        room.header.title.clear();
        room.header.cwd.clear();
        room.agent.cwd.clear();
        st.app.sessions.retain(|s| s.id != 101);
        let mut rt = root_runtime(st, (1280.0, 800.0));

        assert!(
            subtree_texts(&rt, "topbar-101")
                .iter()
                .any(|t| t == "New session"),
            "untitled open session initially shows New session"
        );
        assert!(has(&rt, "composer-wrap"), "composer shows before removal");

        // Now the server reports this session was removed.
        rt.update(|s, _| {
            pp_state::apply_server_event(
                &mut s.app,
                ServerEvent::Missing(MissingEvent {
                    conversation_id: 101,
                    message: "This session was removed.".into(),
                }),
            );
        });
        for step in 4..8 {
            rt.frame(step as f64 * 0.5);
        }

        let topbar_texts = subtree_texts(&rt, "topbar-101");
        assert!(
            topbar_texts.iter().any(|t| t == "Not found"),
            "X-245: removed session topbar must show 'Not found', got {topbar_texts:?}"
        );
        assert!(
            !topbar_texts.iter().any(|t| t == "New session"),
            "X-245: removed session topbar must not show 'New session', got {topbar_texts:?}"
        );
        assert!(
            rt.elements()
                .iter()
                .any(|e| !e.exiting && e.text.as_deref() == Some("This session was removed.")),
            "X-245: transcript must still show the removed message"
        );
        for key in [
            "composer-wrap",
            "composer-column",
            "composer-card",
            "composer-card-inner",
        ] {
            assert!(
                !has(&rt, key),
                "X-245: removed session must hide composer (`{key}` must not render)"
            );
        }
        assert_no_horizontal_overflow(&rt, "topbar-", "X-245 removed session");
    }

    #[test]
    fn t101_x245_removed_session_hides_composer() {
        check_removed_session_from_untitled();
    }

    // ── X-233: More menu composer fallback survives a topbar redraw ────────────────────────────

    #[inline(never)]
    fn check_more_menu_fallback_survives_redraw() {
        let mut st = rich_session_state();
        st.open_inspector(InspectorTab::Changes);
        let mut rt = root_runtime(st, (1280.0, 800.0));
        assert!(has(&rt, "topbar-more-101"), "narrow bar must show More");

        let mut clock = 2.0;
        rt.update(|_, tx| tx.blur());
        for _ in 0..4 {
            clock += 0.25;
            rt.frame(clock);
        }
        assert_eq!(rt.presented_focus_key(), None, "nothing focused before open");
        assert!(!rt.state.workspace_had_focus);

        // Open More menu programmatically with nothing focused.
        rt.update(|s, _| {
            s.topbar_more_menu = Some(TopbarMoreMenu {
                room_id: 101,
                anchor_key: "topbar-more-101".into(),
            });
        });
        for _ in 0..6 {
            clock += 0.25;
            rt.frame(clock);
        }
        assert!(has(&rt, "topbar-more-menu-101"), "More menu must open");
        assert!(
            !rt.state.workspace_had_focus,
            "X-233: focus entering the in-workspace More menu modal must not set workspace_had_focus"
        );

        // Force a real topbar redraw while the More menu stays open.
        rt.update(|s, _| {
            if let Some(room) = s.app.rooms.get_mut(&101) {
                room.header.title = "Redrawn While More Open".into();
            }
        });
        for _ in 0..6 {
            clock += 0.25;
            rt.frame(clock);
        }
        assert!(
            has(&rt, "topbar-more-menu-101"),
            "More menu must still be open after topbar redraw"
        );

        // Escape must still fall back to the composer after the redraw.
        key_press(&mut rt, Key::Escape, &mut clock);
        assert!(!has(&rt, "topbar-more-menu-101"), "Escape must close More menu");
        assert!(
            rt.state.composer_edit.focused,
            "X-233: Escape after topbar redraw must still return focus to composer; focus = {:?}",
            rt.presented_focus_key()
        );

        // Typing goes into the composer.
        rt.key(KeyEvent {
            key: Key::Text("abc".into()),
            mods: Mods::NONE,
        });
        for _ in 0..2 {
            clock += 0.25;
            rt.frame(clock);
        }
        assert!(
            rt.state.composer_edit.text.contains("abc"),
            "X-233: typing after closing More menu must land in composer"
        );

        // After returning to composer, workspace_had_focus must reflect that the workspace now has
        // focus, so opening a subsequent dialog from a focusable opener returns focus to that opener.
        assert!(
            rt.state.workspace_had_focus,
            "X-233: once More menu closes and composer takes focus, workspace_had_focus must become true"
        );
        assert!(
            tab_to(&mut rt, "topbar-title-btn-101", &mut clock),
            "Tab must reach topbar-title-btn-101 from composer"
        );
        key_press(&mut rt, Key::Enter, &mut clock);
        assert_eq!(
            rt.state.overlay,
            Some(Overlay::SessionActions { session_id: 101 })
        );
        key_press(&mut rt, Key::Escape, &mut clock);
        assert_eq!(rt.state.overlay, None);
        assert_eq!(
            rt.presented_focus_key(),
            Some("topbar-title-btn-101"),
            "X-233: subsequent dialog from opener must return focus to opener, not composer"
        );
    }

    #[inline(never)]
    fn check_more_menu_with_opener_survives_redraw() {
        let mut st = rich_session_state();
        st.open_inspector(InspectorTab::Changes);
        let mut rt = root_runtime(st, (1280.0, 800.0));
        let mut clock = 2.0;

        rt.click("topbar-more-101");
        for _ in 0..6 {
            clock += 0.25;
            rt.frame(clock);
        }
        assert!(has(&rt, "topbar-more-menu-101"));

        // Redraw topbar while open.
        rt.update(|s, _| {
            if let Some(room) = s.app.rooms.get_mut(&101) {
                room.header.title = "Redrawn With Opener".into();
            }
        });
        for _ in 0..6 {
            clock += 0.25;
            rt.frame(clock);
        }

        key_press(&mut rt, Key::Escape, &mut clock);
        assert!(!has(&rt, "topbar-more-menu-101"));
        assert_eq!(
            rt.presented_focus_key(),
            Some("topbar-more-101"),
            "X-233: More menu opened from topbar-more-101 must still return focus to it after redraw"
        );
    }

    #[test]
    fn t101_x233_more_menu_fallback_survives_redraw() {
        check_more_menu_fallback_survives_redraw();
        check_more_menu_with_opener_survives_redraw();
    }
}

#[cfg(test)]
mod t118_tests {
    use super::*;
    use crate::text_flow::check::{assert_no_horizontal_overflow, rect_of};
    use pp_protocol::types::{LinkRef, SessionListItem, SubagentSummary};
    use pp_state::ActiveModal;
    use rune::{A11yAuditRule, Env, Key, KeyEvent, Mods, Runtime};

    fn live(rt: &Runtime<DesktopState>, key: &str) -> Option<rune::ElementInfo> {
        rt.elements()
            .into_iter()
            .find(|e| !e.exiting && e.key.as_deref() == Some(key))
    }

    fn key_press(rt: &mut Runtime<DesktopState>, key: Key, clock: &mut f64) {
        rt.key(KeyEvent {
            key,
            mods: Mods::NONE,
        });
        for _ in 0..4 {
            *clock += 0.25;
            rt.frame(*clock);
        }
    }

    fn tab_to(rt: &mut Runtime<DesktopState>, target: &str, clock: &mut f64) -> bool {
        for _ in 0..250 {
            key_press(rt, Key::Tab, clock);
            if rt.presented_focus_key() == Some(target) {
                return true;
            }
        }
        false
    }

    #[inline(never)]
    fn root_runtime(st: DesktopState, view: (f32, f32)) -> Runtime<DesktopState> {
        let mut rt = Runtime::new(st, crate::ui::render_root, view, Env::new(true, 1.0));
        for step in 0..4 {
            rt.frame(step as f64 * 0.5);
        }
        rt
    }

    fn connected_chat_state() -> DesktopState {
        let mut st = DesktopState::new_with_demo(None, None, true);
        st.apply_scene("chat");
        st.app.demo_mode = false;
        st.app.server_url = "https://pocket.example.test".into();
        st.app.connection = pp_state::ConnectionStatus::Connected {
            url: st.app.server_url.clone(),
        };
        st.app.user.id = "u-me".into();
        st.app.user.role = "owner".into();
        st
    }

    fn audit_issues_for_prefix(rt: &Runtime<DesktopState>, prefix: &str) -> Vec<String> {
        rt.a11y_audit()
            .into_iter()
            .filter(|i| i.key.as_deref().is_some_and(|k| k.starts_with(prefix)))
            .filter(|i| {
                matches!(
                    i.rule,
                    A11yAuditRule::UnnamedControl
                        | A11yAuditRule::FocusRoleMismatch
                        | A11yAuditRule::LabelInNameMismatch
                        | A11yAuditRule::SmallTarget
                        | A11yAuditRule::DuplicateSiblingName
                )
            })
            .map(|i| format!("{i:?}"))
            .collect()
    }

    #[inline(never)]
    fn check_session_tabs_keyboard_behavior() {
        let mut st = connected_chat_state();
        st.app.show_session_tabs = true;
        st.app.sidebar_folded = true;
        st.app.sessions_rev = st.app.sessions_rev.wrapping_add(1);

        let ordered: Vec<(ConversationId, String)> = st
            .app
            .ordered_sessions_for_shortcuts()
            .into_iter()
            .take(9)
            .map(|s| (s.id, s.display_title().to_string()))
            .collect();
        assert!(
            ordered.len() >= 3,
            "X-261: chat scene must have at least 3 ordered sessions for tab testing"
        );

        let mut rt = root_runtime(st, (1440.0, 900.0));
        let audit = audit_issues_for_prefix(&rt, "session-tab");
        assert!(
            audit.is_empty(),
            "X-261: session-tab* a11y audit must be clean: {audit:#?}"
        );
        assert_no_horizontal_overflow(&rt, "session-tabs", "X-261 session tabs");

        for (id, title) in &ordered {
            let key = format!("session-tab-{id}");
            let info = live(&rt, &key)
                .unwrap_or_else(|| panic!("X-261: expected `{key}` to render"));
            assert_eq!(info.role, "tab", "X-261: `{key}` must have role=\"tab\"");
            assert!(info.focusable, "X-261: `{key}` must be focusable (Tab stop)");
            let name = info
                .accessible_name
                .as_deref()
                .or(info.label.as_deref())
                .unwrap_or("");
            assert!(
                name.to_lowercase().starts_with(&title.trim().to_lowercase()),
                "X-261: `{key}` name {name:?} must start with visible title {title:?}"
            );
            let r = rect_of(&rt, &key);
            assert!(
                r[2] >= 24.0 && r[3] >= 24.0,
                "X-261: `{key}` hit target must be >= 24x24 pt, got {r:?}"
            );
        }

        let new_info = live(&rt, "session-tab-new")
            .expect("X-261: expected `session-tab-new` to render");
        assert_eq!(
            new_info.role, "button",
            "X-261: `session-tab-new` must have role=\"button\""
        );
        assert!(
            new_info.focusable,
            "X-261: `session-tab-new` must be focusable (Tab stop)"
        );
        let new_name = new_info
            .accessible_name
            .as_deref()
            .or(new_info.label.as_deref())
            .unwrap_or("");
        assert_eq!(new_name, "New Session", "X-261: `session-tab-new` name");
        let new_rect = rect_of(&rt, "session-tab-new");
        assert!(
            new_rect[2] >= 24.0 && new_rect[3] >= 24.0,
            "X-261: `session-tab-new` hit target must be >= 24x24 pt, got {new_rect:?}"
        );

        let key0 = format!("session-tab-{}", ordered[0].0);
        let key1 = format!("session-tab-{}", ordered[1].0);
        let key2 = format!("session-tab-{}", ordered[2].0);
        let last_key = format!("session-tab-{}", ordered[ordered.len() - 1].0);

        // Tab must reach tabs and session-tab-new.
        let mut clock = 2.0;
        for target in [key0.as_str(), key1.as_str(), "session-tab-new"] {
            rt.update(|_, tx| tx.blur());
            clock += 0.25;
            rt.frame(clock);
            assert!(
                tab_to(&mut rt, target, &mut clock),
                "X-261: Tab must reach `{target}`; focus = {:?}",
                rt.presented_focus_key()
            );
        }

        // Left / Right / Home / End navigate between session tabs.
        rt.update(|_, tx| tx.blur());
        clock += 0.25;
        rt.frame(clock);
        assert!(tab_to(&mut rt, &key0, &mut clock));

        key_press(&mut rt, Key::Right, &mut clock);
        assert_eq!(
            rt.presented_focus_key(),
            Some(key1.as_str()),
            "X-261: Right arrow must move focus from tab 0 to tab 1"
        );
        key_press(&mut rt, Key::Left, &mut clock);
        assert_eq!(
            rt.presented_focus_key(),
            Some(key0.as_str()),
            "X-261: Left arrow must move focus back to tab 0"
        );
        key_press(&mut rt, Key::Left, &mut clock);
        assert_eq!(
            rt.presented_focus_key(),
            Some(last_key.as_str()),
            "X-261: Left arrow on first tab must wrap to last tab"
        );
        key_press(&mut rt, Key::Home, &mut clock);
        assert_eq!(
            rt.presented_focus_key(),
            Some(key0.as_str()),
            "X-261: Home must move focus to first tab"
        );
        key_press(&mut rt, Key::End, &mut clock);
        assert_eq!(
            rt.presented_focus_key(),
            Some(last_key.as_str()),
            "X-261: End must move focus to last tab"
        );

        // Return and Space activate focused tabs.
        rt.update(|_, tx| tx.blur());
        clock += 0.25;
        rt.frame(clock);
        assert!(tab_to(&mut rt, &key1, &mut clock));
        key_press(&mut rt, Key::Enter, &mut clock);
        assert_eq!(
            rt.state.app.active_session,
            Some(ordered[1].0),
            "X-261: Return on focused session tab must select that session"
        );

        rt.update(|_, tx| tx.blur());
        clock += 0.25;
        rt.frame(clock);
        assert!(tab_to(&mut rt, &key2, &mut clock));
        key_press(&mut rt, Key::Text(" ".into()), &mut clock);
        assert_eq!(
            rt.state.app.active_session,
            Some(ordered[2].0),
            "X-261: Space on focused session tab must select that session"
        );

        // Return on session-tab-new opens NewSession and Escape returns focus to it.
        rt.update(|_, tx| tx.blur());
        clock += 0.25;
        rt.frame(clock);
        assert!(tab_to(&mut rt, "session-tab-new", &mut clock));
        key_press(&mut rt, Key::Enter, &mut clock);
        assert_eq!(
            rt.state.app.active_modal,
            Some(ActiveModal::NewSession),
            "X-261: Return on session-tab-new must open NewSession modal"
        );
        key_press(&mut rt, Key::Escape, &mut clock);
        assert_eq!(rt.state.app.active_modal, None);
        assert_eq!(
            rt.presented_focus_key(),
            Some("session-tab-new"),
            "X-261: Escape from NewSession must return focus to session-tab-new"
        );
    }

    #[test]
    fn t118_x261_session_tabs_are_tab_stops() {
        check_session_tabs_keyboard_behavior();
    }

    #[inline(never)]
    fn check_linked_bar_keyboard_behavior() {
        let mut st = connected_chat_state();
        st.app.sessions.push(SessionListItem {
            id: 500,
            title: Some("Lead Root".into()),
            cwd: "/work/repo".into(),
            ..Default::default()
        });
        if let Some(s101) = st.app.sessions.iter_mut().find(|s| s.id == 101) {
            s101.linked_from = Some(LinkRef { id: 500 });
        }
        st.app.sessions.push(SessionListItem {
            id: 501,
            title: Some("Child Worker A".into()),
            cwd: "/work/repo".into(),
            linked_from: Some(LinkRef { id: 101 }),
            waiting: true,
            ..Default::default()
        });
        st.app.sessions.push(SessionListItem {
            id: 502,
            title: Some("Child Worker B".into()),
            cwd: "/work/repo".into(),
            linked_from: Some(LinkRef { id: 101 }),
            failed: Some(true),
            ..Default::default()
        });
        st.app.sessions_rev = st.app.sessions_rev.wrapping_add(1);

        let room = st.app.rooms.get_mut(&101).expect("demo room 101");
        room.subagents.clear();
        room.subagents.push(SubagentSummary {
            conversation_id: 910,
            name: "sub-1".into(),
            busy: true,
            ..Default::default()
        });

        let mut rt = root_runtime(st, (1440.0, 900.0));
        let audit = audit_issues_for_prefix(&rt, "linked-");
        assert!(
            audit.is_empty(),
            "X-262: linked-* a11y audit must be clean: {audit:#?}"
        );
        assert_no_horizontal_overflow(&rt, "linked-sessions-bar-101", "X-262 linked bar");

        let table: &[(&str, &str)] = &[
            ("linked-lead-btn-500", "Lead Lead Root"),
            ("linked-kids-btn-101", "2 linked"),
            ("linked-subagents-board-101", "Subagents"),
        ];

        for &(key, visible_prefix) in table {
            let info = live(&rt, key)
                .unwrap_or_else(|| panic!("X-262: expected `{key}` to render in linked bar"));
            assert_eq!(info.role, "button", "X-262: `{key}` must have role=\"button\"");
            assert!(info.focusable, "X-262: `{key}` must be focusable (Tab stop)");
            let name = info
                .accessible_name
                .as_deref()
                .or(info.label.as_deref())
                .unwrap_or("");
            assert!(
                name.to_lowercase()
                    .starts_with(&visible_prefix.to_lowercase()),
                "X-262: `{key}` name {name:?} must start with {visible_prefix:?}"
            );
            let r = rect_of(&rt, key);
            assert!(
                r[2] >= 24.0 && r[3] >= 24.0,
                "X-262: `{key}` hit target must be >= 24x24 pt, got {r:?}"
            );
        }

        let mut clock = 2.0;
        for &(key, _) in table {
            rt.update(|_, tx| tx.blur());
            clock += 0.25;
            rt.frame(clock);
            assert!(
                tab_to(&mut rt, key, &mut clock),
                "X-262: Tab must reach `{key}`; focus = {:?}",
                rt.presented_focus_key()
            );
        }

        // Return on linked-kids-btn-101 opens Family board.
        rt.update(|_, tx| tx.blur());
        clock += 0.25;
        rt.frame(clock);
        assert!(tab_to(&mut rt, "linked-kids-btn-101", &mut clock));
        key_press(&mut rt, Key::Enter, &mut clock);
        assert!(
            matches!(
                rt.state.workspace_board,
                Some(WorkspaceBoard::Family { root_id: 101, .. })
            ),
            "X-262: Return on linked-kids-btn-101 must open Family board, got {:?}",
            rt.state.workspace_board
        );

        // Close board, Space on linked-subagents-board-101 opens Subagents board.
        rt.update(|s, _| s.close_workspace_board());
        for _ in 0..4 {
            clock += 0.25;
            rt.frame(clock);
        }
        rt.update(|_, tx| tx.blur());
        clock += 0.25;
        rt.frame(clock);
        assert!(tab_to(&mut rt, "linked-subagents-board-101", &mut clock));
        key_press(&mut rt, Key::Text(" ".into()), &mut clock);
        assert_eq!(
            rt.state.workspace_board,
            Some(WorkspaceBoard::Subagents),
            "X-262: Space on linked-subagents-board-101 must open Subagents board"
        );

        // Close board, Return on linked-lead-btn-500 jumps to lead session 500.
        rt.update(|s, _| s.close_workspace_board());
        for _ in 0..4 {
            clock += 0.25;
            rt.frame(clock);
        }
        rt.update(|_, tx| tx.blur());
        clock += 0.25;
        rt.frame(clock);
        assert!(tab_to(&mut rt, "linked-lead-btn-500", &mut clock));
        key_press(&mut rt, Key::Enter, &mut clock);
        assert_eq!(
            rt.state.app.active_session,
            Some(500),
            "X-262: Return on linked-lead-btn-500 must switch to lead session 500"
        );
    }

    #[test]
    fn t118_x262_linked_bar_buttons_are_tab_stops() {
        check_linked_bar_keyboard_behavior();
    }

    // ── A11Y-17: X-324 (topbar plan & subagent chips >= 24 pt) and X-28 (instant menu open) ──

    #[inline(never)]
    fn check_x324_topbar_plan_and_subagent_chips(size: (f32, f32), label: &str) {
        let mut st = connected_chat_state();
        st.app.sessions.push(SessionListItem {
            id: 500,
            title: Some("Parent Lead Session".into()),
            cwd: "/work/repo".into(),
            ..Default::default()
        });
        st.app.sessions_rev = st.app.sessions_rev.wrapping_add(1);
        let room = st.app.rooms.get_mut(&101).expect("demo room 101");
        room.header.kind = "subagent".into();
        room.header.parent = Some(pp_protocol::types::ParentRef {
            id: 500,
            title: "Parent Lead Session".into(),
        });
        room.agent.model_name = Some("claude-sonnet-4-6".into());
        room.plan = Some(pp_protocol::types::PlanState {
            on: true,
            by: Some("u-me".into()),
            at: None,
        });

        let rt = root_runtime(st, size);
        let bar_rect = rect_of(&rt, "topbar-row-101");
        assert!(
            (bar_rect[3] - 52.0).abs() < 0.5,
            "X-324 ({label}): topbar height must stay 52 pt, got {bar_rect:?}"
        );

        for key in [
            "topbar-plan-101",
            "topbar-subagent-parent-500",
            "topbar-subagent-model-101",
        ] {
            let info = live(&rt, key)
                .unwrap_or_else(|| panic!("X-324 ({label}): expected `{key}` to render"));
            assert_eq!(info.role, "button", "X-324 ({label}): `{key}` role");
            assert!(info.focusable, "X-324 ({label}): `{key}` focusable");
            let r = rect_of(&rt, key);
            assert!(
                r[2] >= 24.0 && r[3] >= 24.0,
                "X-324 ({label}): `{key}` hit target must be >= 24x24 pt, got {r:?}"
            );
        }

        let small: Vec<_> = rt
            .a11y_audit()
            .into_iter()
            .filter(|i| {
                i.rule == rune::A11yAuditRule::SmallTarget
                    && matches!(
                        i.key.as_deref(),
                        Some(
                            "topbar-plan-101"
                                | "topbar-subagent-parent-500"
                                | "topbar-subagent-model-101"
                        )
                    )
            })
            .collect();
        assert!(
            small.is_empty(),
            "X-324 ({label}): plan and subagent chips must have zero SmallTarget audit issues: {small:#?}"
        );
        assert_no_horizontal_overflow(&rt, "topbar-101", &format!("X-324 {label}"));
    }

    #[test]
    fn a11y17_x324_topbar_plan_and_subagent_chips_24pt() {
        check_x324_topbar_plan_and_subagent_chips((1280.0, 800.0), "1280x800");
        check_x324_topbar_plan_and_subagent_chips((640.0, 800.0), "640x800");
    }

    #[inline(never)]
    fn check_x28_topbar_more_menu_opens_instantly() {
        let mut st = connected_chat_state();
        st.app.motion = pp_state::MotionPref::Reduced;
        st.open_inspector(InspectorTab::Changes);
        let mut rt = root_runtime(st, (900.0, 800.0));
        assert!(
            live(&rt, "topbar-more-101").is_some(),
            "narrow bar must show More button"
        );

        let (x, y) = rt
            .find("topbar-more-101")
            .expect("topbar-more-101 click point");
        rt.pointer_move(x, y);
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(1.0 / 60.0);

        let menu = live(&rt, "topbar-more-menu-101")
            .expect("X-28: pressing topbar-more-101 must mount topbar-more-menu-101 on frame 1");
        assert!(
            menu.opacity >= 0.99,
            "X-28: topbar-more-menu-101 must open at full opacity on frame 1 (got {:.3})",
            menu.opacity
        );

        // Close still works cleanly via Escape.
        let mut clock = 2.0;
        key_press(&mut rt, Key::Escape, &mut clock);
        assert!(
            live(&rt, "topbar-more-menu-101").is_none(),
            "X-28: Escape must still close topbar-more-menu-101"
        );
    }

    #[inline(never)]
    fn check_x28_send_mode_menu_opens_instantly() {
        let mut st = connected_chat_state();
        st.app.motion = pp_state::MotionPref::Reduced;
        if let Some(room) = st.app.rooms.get_mut(&101) {
            room.live.busy = true;
        }
        st.app.send_mode = pp_state::SendMode::Steer;
        let mut rt = root_runtime(st, (1280.0, 800.0));
        assert!(
            live(&rt, "composer-send-mode-segment").is_some(),
            "busy room must show composer-send-mode-segment"
        );

        let (x, y) = rt
            .find("composer-send-mode-segment")
            .expect("composer-send-mode-segment click point");
        rt.pointer_move(x, y);
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(1.0 / 60.0);

        let menu = live(&rt, "composer-send-mode-menu").expect(
            "X-28: pressing composer-send-mode-segment must mount composer-send-mode-menu on frame 1",
        );
        assert!(
            menu.opacity >= 0.99,
            "X-28: composer-send-mode-menu must open at full opacity on frame 1 (got {:.3})",
            menu.opacity
        );

        // Picking an option still updates send_mode and closes the menu.
        rt.click("send-mode-interrupt");
        for _ in 0..4 {
            rt.frame(0.25);
        }
        assert_eq!(rt.state.app.send_mode, pp_state::SendMode::Interrupt);
        assert!(
            live(&rt, "composer-send-mode-menu").is_none(),
            "X-28: selecting an option must still close composer-send-mode-menu"
        );
    }

    #[test]
    fn more_menu_fades_from_anchor_with_full_motion() {
        let mut st = connected_chat_state();
        st.app.motion = pp_state::MotionPref::Full;
        st.open_inspector(InspectorTab::Changes);
        let mut rt = root_runtime(st, (900.0, 800.0));
        rt.click("topbar-more-101");
        rt.frame(0.04);
        let menu = live(&rt, "topbar-more-menu-101").unwrap();
        assert!(menu.opacity > 0.0 && menu.opacity < 1.0);
        assert!(menu.rect[1] < menu.target[1]);
        rt.frame(0.11);
        assert_eq!(live(&rt, "topbar-more-menu-101").unwrap().opacity, 1.0);
    }

    #[test]
    fn a11y17_x28_more_and_send_mode_menus_open_at_full_opacity() {
        check_x28_topbar_more_menu_opens_instantly();
        check_x28_send_mode_menu_opens_instantly();
    }
}
