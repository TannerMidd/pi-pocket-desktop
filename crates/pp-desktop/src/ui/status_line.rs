use std::collections::BTreeSet;
use std::rc::Rc;

use pp_protocol::types::{
    AgyRunSummary, AskSomeoneQuestion, ConversationId, GondolinSandbox, GuardDisplayState,
    UsageSnapshot,
};
use pp_state::{ActiveModal, ConnectionStatus, InspectorTab, RoomState};
use rune::{Color, Cursor, El, Icon, TextStyle, col, el, row, spacer, text};
use rune_kit::Kit;

use crate::app_state::{AgyRunViewerState, DesktopState, Overlay};
use crate::theme_kit::PocketTokens;
use crate::ui::icons;
use crate::worker::BackendCommand;

/// Renders the single-line status footer: connection, context window, Antigravity runs,
/// Ask-Someone, Gondolin sandbox, people here, reply speed, cache, provider usage, session spend,
/// background jobs, schedules, guard, and shortcuts.
///
/// The line never cuts an item. When the items do not fit the width of the bar, the line
/// takes shorter forms and then drops whole items in the order of [`MOVES`] (as the web
/// app's `fitStatus` in `web/status-line.js` does), until the items fit. The connection
/// and the context window always stay.
pub fn render_status_line(s: &DesktopState, room: Option<&RoomState>, k: &Kit) -> El {
    let t = *k.ext::<PocketTokens>();
    let (form, items) = fit(s, room, k, &t, bar_width());

    let gap = form.gap();
    let mut left = row().key("status-left").items_center().gap(gap);
    let mut right = row().key("status-right").items_center().gap(gap);
    for (slot, item) in items {
        if slot.is_left() {
            left = left.child(item.into_el(k));
        } else {
            right = right.child(item.into_el(k));
        }
    }

    row()
        .key(BAR_KEY)
        .w_full()
        .min_h(28.0)
        .py(1.0)
        .items_center()
        .gap(gap)
        .px(BAR_PAD_X)
        .clip_x()
        .fill(t.rail)
        .border_sides([1.0, 0.0, 0.0, 0.0], t.hair)
        .child(left)
        .child(spacer())
        .child(right)
}

const BAR_KEY: &str = "status-line";
const BAR_PAD_X: f32 = 12.0;
/// Space kept free at the end of the line, so that rounding never puts an item past the bar.
const SLACK: f32 = 1.0;
/// The widest text a connection pill shows: a longer host or error gets its short form.
const CONNECTION_TEXT_MAX: f32 = 180.0;

/// The form and items of the line for a bar `avail` points wide: the first form in [`MOVES`]
/// whose items fit.
fn fit(
    s: &DesktopState,
    room: Option<&RoomState>,
    k: &Kit,
    t: &PocketTokens,
    avail: f32,
) -> (Form, Vec<(Slot, Pill)>) {
    let mut form = Form::FULL;
    let mut items = build_items(s, room, k, t, form);
    let mut spare = avail - line_width(&items, form);
    for step in MOVES {
        if spare >= 0.0 {
            break;
        }
        let next = form.with(*step);
        if next == form {
            continue;
        }
        form = next;
        if matches!(step, Move::Drop(slot) if !items.iter().any(|(s, _)| s == slot)) {
            continue;
        }
        items = build_items(s, room, k, t, form);
        spare = avail - line_width(&items, form);
    }

    // Choose the form at natural widths. Never shorten or drop an item for digit padding.
    for part in items.iter_mut().flat_map(|(_, pill)| &mut pill.parts) {
        if let Part::Readout(_, _, _, width, reserved) = part {
            let extra = *reserved - *width;
            if extra > 0.0 && extra <= spare {
                *width = *reserved;
                spare -= extra;
            }
        }
    }
    (form, items)
}

/// The width of the bar in the last layout: the window width before the first layout, and no
/// limit outside a view build.
fn bar_width() -> f32 {
    rune::memo::layout_with(BAR_KEY, |r: [f32; 4]| (r[2] * 2.0).round() / 2.0)
        .or_else(rune::memo::window_width)
        .unwrap_or(f32::INFINITY)
}

/// The width the items take on one row, with the padding of the bar.
fn line_width(items: &[(Slot, Pill)], form: Form) -> f32 {
    let gap = form.gap();
    let cluster = |left: bool| {
        let widths: Vec<f32> = items
            .iter()
            .filter(|(slot, _)| slot.is_left() == left)
            .map(|(_, item)| item.width())
            .collect();
        widths.iter().sum::<f32>() + gap * widths.len().saturating_sub(1) as f32
    };
    // Left cluster, spacer, right cluster: two gaps.
    BAR_PAD_X * 2.0 + cluster(true) + cluster(false) + gap * 2.0 + SLACK
}

// ---------------------------------------------------------------------------
// Priority: shorter forms, then whole items
// ---------------------------------------------------------------------------

/// The items of the line, in their default order on it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Slot {
    Connection,
    Reconnect,
    Context,
    Agy,
    Ask,
    Sandbox,
    People,
    Perf,
    Cache,
    Usage,
    Spend,
    Jobs,
    Schedules,
    Guard,
    Help,
}

const LEFT_FIXED_START: &[Slot] = &[Slot::Connection, Slot::Reconnect];
const LEFT_MOVABLE: &[Slot] = &[
    Slot::Context,
    Slot::Agy,
    Slot::Ask,
    Slot::Sandbox,
    Slot::People,
];
const RIGHT_MOVABLE: &[Slot] = &[
    Slot::Perf,
    Slot::Cache,
    Slot::Usage,
    Slot::Spend,
    Slot::Jobs,
    Slot::Schedules,
    Slot::Help,
];
const RIGHT_FIXED_END: &[Slot] = &[Slot::Guard];

impl Slot {
    /// Persistent slot id matching web `web/status-line.js` (`core:*`) or `desktop:*` for
    /// desktop-only slots (P-116).
    pub(crate) fn id(self) -> &'static str {
        match self {
            Self::Connection => "core:connection",
            Self::Reconnect => "desktop:reconnect",
            Self::Context => "core:context",
            Self::Agy => "desktop:agy",
            Self::Ask => "desktop:ask",
            Self::Sandbox => "desktop:sandbox",
            Self::People => "core:here",
            Self::Perf => "core:speed",
            Self::Cache => "core:cache",
            Self::Usage => "core:usage",
            Self::Spend => "core:spend",
            Self::Jobs => "core:background",
            Self::Schedules => "core:schedules",
            Self::Guard => "core:guard",
            Self::Help => "desktop:help",
        }
    }

    /// URL-safe slug derived from [`Self::id`] for stable element keys in Appearance.
    pub(crate) fn key_slug(self) -> &'static str {
        match self {
            Self::Connection => "core-connection",
            Self::Reconnect => "desktop-reconnect",
            Self::Context => "core-context",
            Self::Agy => "desktop-agy",
            Self::Ask => "desktop-ask",
            Self::Sandbox => "desktop-sandbox",
            Self::People => "core-here",
            Self::Perf => "core-speed",
            Self::Cache => "core-cache",
            Self::Usage => "core-usage",
            Self::Spend => "core-spend",
            Self::Jobs => "core-background",
            Self::Schedules => "core-schedules",
            Self::Guard => "core-guard",
            Self::Help => "desktop-help",
        }
    }

    /// Human-readable item label matching web `web/status-line.js` (P-116).
    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Connection => "Connection",
            Self::Reconnect => "Reconnect",
            Self::Context => "Context",
            Self::Agy => "Antigravity runs",
            Self::Ask => "Ask Someone",
            Self::Sandbox => "Sandbox",
            Self::People => "People here",
            Self::Perf => "Reply speed",
            Self::Cache => "Cache",
            Self::Usage => "Provider usage",
            Self::Spend => "Spend",
            Self::Jobs => "Background tasks",
            Self::Schedules => "Scheduled messages",
            Self::Guard => "Lancet Guard",
            Self::Help => "Keyboard shortcuts",
        }
    }

    /// Secondary note shown under the item label in Appearance, if any.
    pub(crate) fn note(self) -> Option<&'static str> {
        match self {
            Self::Connection => Some("Always shown"),
            Self::Usage => Some("Owner only"),
            Self::Guard => Some("Always shown · Ends the line"),
            _ => None,
        }
    }

    pub(crate) fn is_left(self) -> bool {
        matches!(
            self,
            Self::Connection
                | Self::Reconnect
                | Self::Context
                | Self::Agy
                | Self::Ask
                | Self::Sandbox
                | Self::People
        )
    }

    /// Fixed items cannot be hidden or moved out of their anchor position (Connection + its
    /// offline Reconnect companion at the start; Lancet Guard at the end).
    pub(crate) fn is_fixed(self) -> bool {
        matches!(self, Self::Connection | Self::Reconnect | Self::Guard)
    }

    /// Whether the slot gets its own row in Appearance -> Status line items.
    /// `Reconnect` is the offline companion of `Connection` (which web renders as one pill).
    pub(crate) fn show_in_settings(self) -> bool {
        !matches!(self, Self::Reconnect)
    }

    fn bit(self) -> u16 {
        1 << self as u16
    }
}

/// One status line slot in its resolved order and visibility (P-116).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct ArrangedSlot {
    pub(crate) slot: Slot,
    pub(crate) hidden: bool,
}

/// Applies `order` within one movable cluster using the web `slots.js` `reorder` semantics:
/// named slots take the positions they held in `defaults` in the order `order` gives, while
/// unnamed slots keep their default positions.
fn reorder_cluster(defaults: &[Slot], order: &[String]) -> Vec<Slot> {
    let mut items = defaults.to_vec();
    crate::ext_ui::slots::apply_slot_order(&mut items, order, |s| Some(s.id()));
    items
}

/// Resolves all status line slots in cluster-preserving order with fixed anchors kept in place:
/// `Connection` (+ `Reconnect`) start the left cluster and `Guard` always ends the right cluster.
pub(crate) fn arranged_slots(order: &[String], hidden: &BTreeSet<String>) -> Vec<ArrangedSlot> {
    let mut out = Vec::with_capacity(15);
    let push_one = |out: &mut Vec<ArrangedSlot>, slot: Slot| {
        out.push(ArrangedSlot {
            slot,
            hidden: !slot.is_fixed() && hidden.contains(slot.id()),
        });
    };
    for &slot in LEFT_FIXED_START {
        push_one(&mut out, slot);
    }
    for slot in reorder_cluster(LEFT_MOVABLE, order) {
        push_one(&mut out, slot);
    }
    for slot in reorder_cluster(RIGHT_MOVABLE, order) {
        push_one(&mut out, slot);
    }
    for &slot in RIGHT_FIXED_END {
        push_one(&mut out, slot);
    }
    out
}

/// `true` when the user has customized status line order or visibility (controls Reset visibility).
pub(crate) fn has_custom_status_layout(order: &[String], hidden: &BTreeSet<String>) -> bool {
    !order.is_empty() || !hidden.is_empty()
}

/// Shows or hides a non-fixed status line slot (no-op for fixed slots like Connection and Guard).
pub(crate) fn set_status_slot_shown(hidden: &mut BTreeSet<String>, slot: Slot, shown: bool) {
    if slot.is_fixed() {
        return;
    }
    if shown {
        hidden.remove(slot.id());
    } else {
        hidden.insert(slot.id().to_string());
    }
}

/// Moves a movable status line slot by `delta` (`-1` up / earlier, `+1` down / later) within its
/// cluster. Clears `order` if the result returns to the default order.
pub(crate) fn move_status_slot(order: &mut Vec<String>, slot: Slot, delta: isize) {
    if slot.is_fixed() {
        return;
    }
    let mut left = reorder_cluster(LEFT_MOVABLE, order);
    let mut right = reorder_cluster(RIGHT_MOVABLE, order);
    let cluster = if slot.is_left() {
        &mut left
    } else {
        &mut right
    };
    let Some(at) = cluster.iter().position(|&s| s == slot) else {
        return;
    };
    let to = at as isize + delta;
    if to < 0 || to >= cluster.len() as isize {
        return;
    }
    cluster.swap(at, to as usize);
    if left.as_slice() == LEFT_MOVABLE && right.as_slice() == RIGHT_MOVABLE {
        order.clear();
    } else {
        *order = left
            .into_iter()
            .chain(right)
            .map(|s| s.id().to_string())
            .collect();
    }
}

/// Restores default status line order and visibility.
pub(crate) fn reset_status_slots(order: &mut Vec<String>, hidden: &mut BTreeSet<String>) {
    order.clear();
    hidden.clear();
}

/// A shorter form of one or more items.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Short {
    /// Smaller gaps; jobs and schedules show only their count next to the icon.
    Words,
    /// People: the count, without "here".
    Here,
    /// Sandbox: "Sandbox", without the state suffix (`gondolin/index.js:124`).
    Sandbox,
    /// Provider usage: the percentage without the window tag.
    Window,
    /// Provider usage: the percentage without " used".
    Used,
    /// Context: the meter and the percentage, without the word.
    Context,
    /// Connection: the dot only when connected, a short word otherwise.
    Host,
    /// Guard: the shield only.
    Guard,
    /// Context: the percentage only.
    Bare,
}

impl Short {
    fn bit(self) -> u16 {
        1 << self as u16
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Move {
    Short(Short),
    Drop(Slot),
}

/// The order in which a narrow line gets shorter: shorter forms first, then whole items, the
/// least needed first. The connection and the context are never dropped.
const MOVES: &[Move] = &[
    Move::Drop(Slot::Help),
    Move::Short(Short::Words),
    Move::Short(Short::Here),
    Move::Drop(Slot::Cache),
    Move::Drop(Slot::Perf),
    Move::Short(Short::Sandbox),
    Move::Short(Short::Window),
    Move::Short(Short::Used),
    Move::Short(Short::Context),
    Move::Short(Short::Host),
    Move::Short(Short::Guard),
    Move::Drop(Slot::People),
    Move::Drop(Slot::Usage),
    Move::Drop(Slot::Spend),
    Move::Drop(Slot::Jobs),
    Move::Drop(Slot::Schedules),
    Move::Drop(Slot::Guard),
    Move::Drop(Slot::Agy),
    Move::Drop(Slot::Ask),
    Move::Drop(Slot::Sandbox),
    Move::Short(Short::Bare),
];

/// The shorter forms and dropped items that the line uses.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct Form {
    shorts: u16,
    drops: u16,
}

impl Form {
    const FULL: Form = Form {
        shorts: 0,
        drops: 0,
    };

    fn with(self, step: Move) -> Self {
        match step {
            Move::Short(short) => Form {
                shorts: self.shorts | short.bit(),
                ..self
            },
            Move::Drop(slot) => Form {
                drops: self.drops | slot.bit(),
                ..self
            },
        }
    }

    fn short(self, short: Short) -> bool {
        self.shorts & short.bit() != 0
    }

    fn shows(self, slot: Slot) -> bool {
        self.drops & slot.bit() == 0
    }

    fn gap(self) -> f32 {
        if self.short(Short::Words) { 6.0 } else { 10.0 }
    }
}

// ---------------------------------------------------------------------------
// Item model: one description gives both the element and its width
// ---------------------------------------------------------------------------

enum Part {
    Text(String, TextStyle, Color),
    Readout(String, TextStyle, Color, f32, f32),
    Dot(f32, Color),
    /// A dot that pulses, keyed (`ui/working_mark.rs`, OWN-1c).
    Pulse(&'static str, f32, Color),
    Icon(&'static Icon, f32, Color),
    Meter { w: f32, frac: f32, fill: Color },
}

impl Part {
    fn readout(value: String, sample: &str, style: TextStyle, color: Color) -> Self {
        let width = text_width(&value, style);
        Self::Readout(value, style, color, width, text_width(sample, style))
    }

    fn width(&self) -> f32 {
        match self {
            Part::Text(s, style, _) => text_width(s, *style),
            Part::Readout(_, _, _, width, _) => *width,
            Part::Dot(size, _) | Part::Pulse(_, size, _) | Part::Icon(_, size, _) => *size,
            Part::Meter { w, .. } => *w,
        }
    }

    fn into_el(self, t: &PocketTokens) -> El {
        match self {
            Part::Text(s, style, color) => text(s).font(style).color(color),
            Part::Readout(s, style, color, width, _) => text(s).font(style).color(color).min_w(width),
            Part::Dot(size, color) => el().size(size, size).radius(size / 2.0).fill(color),
            Part::Pulse(key, size, color) => crate::ui::working_mark::working_mark(
                crate::ui::working_mark::WorkingKind::Pulse,
                size,
                color,
                key,
                t,
            ),
            Part::Icon(glyph, size, color) => icons::svg(glyph, size, color).a11y_hidden(),
            Part::Meter { w, frac, fill } => col()
                .w(w)
                .h(3.5)
                .radius(t.r_pill)
                .fill(t.hair_strong)
                .clip_rounded(t.r_pill)
                .child(
                    el().key("status-context-fill")
                        .w_frac(frac)
                        .h_full()
                        .frame_motion(super::motion::meter())
                        .fill(fill),
                ),
        }
    }
}

type Press = Rc<dyn Fn(&mut DesktopState)>;

struct Action {
    label: String,
    help: String,
    press: Press,
}

/// One item of the line: a row of parts, or a square button when `square` is set.
struct Pill {
    key: &'static str,
    action: Option<Action>,
    keyboard_button: bool,
    px: f32,
    gap: f32,
    radius: f32,
    fill: Color,
    hover: Color,
    border: Option<Color>,
    square: Option<f32>,
    parts: Vec<Part>,
    tokens: PocketTokens,
}

const BORDER_W: f32 = 1.0;
/// Minimum interactive hit target size (WCAG 2.5.8, AY-16).
const MIN_HIT: f32 = 24.0;

impl Pill {
    fn new(key: &'static str, t: &PocketTokens) -> Self {
        Pill {
            key,
            action: None,
            keyboard_button: false,
            px: 0.0,
            gap: 0.0,
            radius: t.r_row,
            fill: Color::TRANSPARENT,
            hover: Color::TRANSPARENT,
            border: None,
            square: None,
            parts: Vec::new(),
            tokens: *t,
        }
    }

    /// The 24 pt keyboard button form (AY-16). Every pill with an action is a keyboard button
    /// of at least 24x24 pt (X-195, AY-16).
    fn keyboard_button(mut self) -> Self {
        self.keyboard_button = true;
        self
    }

    fn button(
        mut self,
        label: impl Into<String>,
        help: impl Into<String>,
        press: impl Fn(&mut DesktopState) + 'static,
    ) -> Self {
        self.action = Some(Action {
            label: label.into(),
            help: help.into(),
            press: Rc::new(press),
        });
        self
    }

    fn px(mut self, px: f32) -> Self {
        self.px = px;
        self
    }

    fn gap(mut self, gap: f32) -> Self {
        self.gap = gap;
        self
    }

    fn radius(mut self, radius: f32) -> Self {
        self.radius = radius;
        self
    }

    fn fill(mut self, fill: Color) -> Self {
        self.fill = fill;
        self
    }

    fn hover(mut self, hover: Color) -> Self {
        self.hover = hover;
        self
    }

    fn border(mut self, border: Option<Color>) -> Self {
        self.border = border;
        self
    }

    fn part(mut self, part: Part) -> Self {
        self.parts.push(part);
        self
    }

    fn width(&self) -> f32 {
        if let Some(side) = self.square {
            return side;
        }
        let parts: f32 = self.parts.iter().map(Part::width).sum();
        let gaps = self.gap * self.parts.len().saturating_sub(1) as f32;
        // Rune draws a border inside the box: it takes no width.
        let natural = self.px * 2.0 + parts + gaps;
        if self.action.is_some() {
            natural.max(MIN_HIT)
        } else {
            natural
        }
    }

    fn into_el(self, k: &Kit) -> El {
        let t = self.tokens;
        let is_button = self.action.is_some();
        let mut out = row()
            .key(self.key)
            .items_center()
            .radius(self.radius)
            .fill(self.fill);
        out = match self.square {
            Some(side) => out.center().size(side, side),
            None => {
                let row = out
                    .min_h(if self.keyboard_button || is_button {
                        MIN_HIT
                    } else {
                        20.0
                    })
                    .gap(self.gap)
                    .px(self.px);
                if is_button {
                    row.min_w(MIN_HIT).justify_center()
                } else {
                    row
                }
            }
        };
        if let Some(border) = self.border {
            out = out.border(BORDER_W, border);
        }
        if let Some(action) = self.action {
            let press = action.press;
            // X-195: every pill with an action is a keyboard button (Tab stop, focus on a
            // press, Return and Space), so a dialog that it opens gives focus back to it.
            let fr = k
                .metrics
                .focus_ring
                .unwrap_or_else(|| rune_kit::FocusRingMetrics::kit(k));
            out = k.focus_ring(
                out.help(action.help)
                    .cursor(Cursor::Pointer)
                    .hit()
                    .hover_fill(self.hover),
                fr.width,
                fr.offset,
            );
            for part in self.parts {
                out = out.child(part.into_el(&t));
            }
            return rune_kit::headless::Button::new(out)
                .label(action.label)
                .press_on_return(true)
                .on_press(move |s: &mut DesktopState| press(s))
                .build();
        }
        for part in self.parts {
            out = out.child(part.into_el(&t));
        }
        out
    }
}

fn text_width(s: &str, style: TextStyle) -> f32 {
    rune::text::measure(s, &[], style, None).0
}

// ---------------------------------------------------------------------------
// Items
// ---------------------------------------------------------------------------

fn build_slot(
    slot: Slot,
    s: &DesktopState,
    room: Option<&RoomState>,
    k: &Kit,
    t: &PocketTokens,
    form: Form,
) -> Option<Pill> {
    match slot {
        Slot::Connection => Some(connection_pill(s, k, t, form)),
        Slot::Reconnect => reconnect_pill(s, k, t),
        Slot::Context => room.and_then(|r| context_pill(r, k, t, form)),
        Slot::Agy => room.and_then(|r| {
            crate::ui::server_compat::server_feature_available(
                s,
                crate::ui::server_compat::ServerFeature::Antigravity,
            )
            .then(|| agy_pill(r.header.id, &r.agy_runs, k, t))
            .flatten()
        }),
        Slot::Ask => room.and_then(|r| ask_someone_pill(r.header.id, &r.ask_someone_questions, k, t)),
        Slot::Sandbox => room.and_then(|r| sandbox_pill(s, r, k, t, form)),
        Slot::People => room.and_then(|r| people_pill(r, k, t, form)),
        Slot::Perf => room.and_then(|r| {
            let (perf, sample) = format_perf_readout(r.stats.ttft_ms, r.stats.tokens_per_sec)?;
            Some(Pill::new("status-perf", t).part(Part::readout(
                perf, sample, k.ty.small.mono(), t.muted,
            )))
        }),
        Slot::Cache => room.and_then(|r| cache_readout(r, k, t)),
        Slot::Usage => s
            .app
            .usage_snapshot
            .as_ref()
            .and_then(|snap| usage_status_pill(s, room, snap, k, t, form)),
        Slot::Spend => room.and_then(|r| spend_pill(s, r, k, t)),
        Slot::Jobs => room.and_then(|r| background_jobs_pill(s, r, k, t, form)),
        Slot::Schedules => room.and_then(|r| schedules_pill(r, k, t, form)),
        Slot::Guard => guard_pill(s, k, t, form),
        Slot::Help => Some(shortcuts_button(t)),
    }
}

fn build_items(
    s: &DesktopState,
    room: Option<&RoomState>,
    k: &Kit,
    t: &PocketTokens,
    form: Form,
) -> Vec<(Slot, Pill)> {
    let mut out: Vec<(Slot, Pill)> = Vec::new();
    for entry in arranged_slots(&s.app.status_order, &s.app.status_hidden) {
        if entry.hidden || !form.shows(entry.slot) {
            continue;
        }
        if let Some(item) = build_slot(entry.slot, s, room, k, t, form) {
            out.push((entry.slot, item));
        }
    }
    out
}

/// True when no live connection has been established yet or retries have stopped (X-136).
fn is_offline_state(s: &DesktopState) -> bool {
    if s.app.demo_mode {
        return false;
    }
    match &s.app.connection {
        ConnectionStatus::Disconnected | ConnectionStatus::Error { .. } => true,
        ConnectionStatus::Reconnecting { .. } => {
            s.app.connection_id.is_none()
                || (s.app.connect_trial.is_some() && !s.app.connect_keeps_current)
        }
        ConnectionStatus::Connected { .. }
        | ConnectionStatus::Discovering
        | ConnectionStatus::Connecting { .. } => false,
    }
}

/// True when the status line offers a direct "Reconnect" try-now button (X-136).
fn show_reconnect_button(s: &DesktopState) -> bool {
    if s.app.demo_mode {
        return false;
    }
    matches!(
        s.app.connection,
        ConnectionStatus::Disconnected
            | ConnectionStatus::Error { .. }
            | ConnectionStatus::Reconnecting { .. }
    )
}

/// Asks the worker to connect now to the current server address (or opens the Connect dialog if
/// no server address is configured yet; X-136).
fn reconnect_now(s: &mut DesktopState) {
    let url = s
        .app
        .connection
        .url()
        .map(str::trim)
        .filter(|u| !u.is_empty())
        .or_else(|| {
            let u = s.app.server_url.trim();
            (!u.is_empty()).then_some(u)
        })
        .map(str::to_string);

    let Some(url) = url else {
        s.run_named_action("connect");
        return;
    };

    let origin = pp_state::normalize_origin(&url);
    let token = if !s.app.server_token.trim().is_empty()
        && origin == pp_state::normalize_origin(&s.app.server_url)
    {
        s.app.server_token.clone()
    } else {
        origin
            .as_deref()
            .and_then(|o| s.app.server_tokens.get(o))
            .cloned()
            .unwrap_or_default()
    };

    s.dispatch(pp_state::AppAction::Connect { url, token });
}

fn reconnect_pill(s: &DesktopState, k: &Kit, t: &PocketTokens) -> Option<Pill> {
    if !show_reconnect_button(s) {
        return None;
    }
    let offline = is_offline_state(s);
    let (fg, bg, hover, border) = if offline {
        (
            t.warn,
            t.warn_soft,
            t.warn.alpha(0.22),
            Some(t.warn.alpha(0.38)),
        )
    } else {
        (t.body, t.card, k.c.hover, Some(t.hair_strong))
    };
    Some(
        Pill::new("status-reconnect-btn", t)
            .button("Reconnect", "Try reconnecting now", reconnect_now)
            .keyboard_button()
            .px(7.0)
            .radius(t.r_pill)
            .fill(bg)
            .hover(hover)
            .border(border)
            .part(Part::Text("Reconnect".into(), k.ty.small_medium, fg)),
    )
}

fn connection_pill(s: &DesktopState, k: &Kit, t: &PocketTokens, form: Form) -> Pill {
    let demo = s.app.demo_mode;
    let offline = is_offline_state(s);
    let (dot_color, label, short, help) = if offline {
        let detail = match &s.app.connection {
            ConnectionStatus::Error { message } => pp_state::readable_connection_error(message),
            ConnectionStatus::Reconnecting { reason, .. } => {
                pp_state::readable_connection_error(reason)
            }
            _ => String::new(),
        };
        let help = if detail.is_empty() {
            "Configure Pi Pocket server connection".to_string()
        } else {
            format!("Offline ({detail}) — configure Pi Pocket server connection")
        };
        (t.err, "Offline".to_string(), "Offline".to_string(), help)
    } else {
        let help = "Configure Pi Pocket server connection".to_string();
        match &s.app.connection {
            ConnectionStatus::Connected { url } => {
                let label = if demo {
                    "Demo Mode".to_string()
                } else {
                    display_host(url)
                };
                (t.ok, label, String::new(), help)
            }
            ConnectionStatus::Discovering => (
                t.warn,
                "Discovering…".to_string(),
                "Discovering…".into(),
                help,
            ),
            ConnectionStatus::Connecting { url } => (
                t.warn,
                format!("Connecting · {}", display_host(url)),
                "Connecting…".into(),
                help,
            ),
            ConnectionStatus::Reconnecting { attempt, .. } => (
                t.warn,
                format!("Reconnecting ({attempt})…"),
                "Reconnecting…".into(),
                help,
            ),
            ConnectionStatus::Disconnected | ConnectionStatus::Error { .. } => {
                // Only reachable here when `demo_mode` is true.
                (t.err, "Demo Mode".to_string(), "Demo Mode".to_string(), help)
            }
        }
    };

    let style = k.ty.small.mono();
    let shown = if form.short(Short::Host) || text_width(&label, style) > CONNECTION_TEXT_MAX {
        short
    } else {
        label.clone()
    };

    let name = if shown.is_empty() {
        format!("Server connection: {label}")
    } else {
        format!("{shown}: server connection")
    };
    let text_color = if offline { t.text } else { t.muted };
    let mut pill = Pill::new("status-connection-pill", t)
        .button(name, help, |s: &mut DesktopState| {
            s.run_named_action("connect")
        })
        .keyboard_button()
        .px(6.0)
        .gap(6.0)
        .hover(k.c.hover)
        .part(Part::Dot(6.5, dot_color));
    if !shown.is_empty() {
        pill = pill.part(Part::Text(shown, style, text_color));
    }
    pill
}

fn context_pill(r: &RoomState, k: &Kit, t: &PocketTokens, form: Form) -> Option<Pill> {
    let open_context = |s: &mut DesktopState| {
        s.sync_auto_compact_edit();
        s.app.active_modal = Some(ActiveModal::ContextInfo);
    };

    if let Some(pct) = r.context_percent() {
        let clamped = pct.clamp(0.0, 100.0);
        let fill_color = if clamped >= 90.0 {
            t.err
        } else if clamped >= 75.0 {
            t.warn
        } else {
            t.brand
        };
        let pct_color = if clamped >= 75.0 { fill_color } else { t.text };
        let frac = (clamped / 100.0).clamp(0.0, 1.0);

        let mut pill = Pill::new("status-context-meter", t)
            .button(
                if form.short(Short::Context) {
                    format!("{:.0}% of the context window used", clamped.round())
                } else {
                    format!("context {:.0}% used", clamped.round())
                },
                "Inspect context window, auto-compact & token breakdown",
                open_context,
            )
            .keyboard_button()
            .px(6.0)
            .gap(6.0)
            .hover(k.c.hover);
        if !form.short(Short::Context) {
            pill = pill.part(Part::Text("context".into(), k.ty.small, t.muted));
        }
        if !form.short(Short::Bare) {
            pill = pill.part(Part::Meter {
                w: 38.0,
                frac: frac.max(if clamped > 0.0 { 0.04 } else { 0.0 }),
                fill: fill_color,
            });
        }
        return Some(pill.part(Part::readout(
            format!("{:.0}%", clamped.round()),
            "100%",
            k.ty.small_medium.mono(),
            pct_color,
        )));
    }

    let tokens = r.stats.context_tokens.filter(|&n| n > 0)?;
    let amount = format_compact_tokens(tokens);
    let label = if form.short(Short::Context) {
        amount
    } else {
        format!("context — {amount}")
    };
    Some(
        Pill::new("status-context-tokens", t)
            .button(
                format!("{label}: inspect context usage"),
                "Inspect context window & token breakdown",
                open_context,
            )
            .keyboard_button()
            .px(6.0)
            .gap(5.0)
            .hover(k.c.hover)
            .part(Part::Text(label, k.ty.small.mono(), t.muted)),
    )
}

fn agy_pill(
    room_id: ConversationId,
    runs: &[AgyRunSummary],
    k: &Kit,
    t: &PocketTokens,
) -> Option<Pill> {
    if runs.is_empty() {
        return None;
    }

    let active_runs: Vec<&AgyRunSummary> = runs.iter().filter(|r| is_agy_run_active(r)).collect();
    let active_count = active_runs.len();
    let total_count = runs.len();

    let (is_active, count, direct_run_id) = if active_count == 1 {
        (true, 1, Some(active_runs[0].id.clone()))
    } else if active_count > 1 {
        (true, active_count, None)
    } else if total_count == 1 {
        (false, 1, Some(runs[0].id.clone()))
    } else {
        (false, total_count, None)
    };

    let label = format!("AGY · {count}");
    let help = if is_active {
        format!("{count} active Antigravity run(s) — click to inspect")
    } else {
        format!("{count} Antigravity run(s) — click to view")
    };

    let mut pill = Pill::new("status-agy-pill", t)
        .button(label.clone(), help, move |s: &mut DesktopState| {
            if let Some(run_id) = direct_run_id.clone() {
                s.agy_run_viewer = Some(Box::new(AgyRunViewerState {
                    conv_id: room_id,
                    run_id: run_id.clone(),
                    steps: None,
                    raw_mode: false,
                    raw_output: None,
                    steer_draft: String::new(),
                }));
                s.open_overlay(Overlay::AgyRunView);
                s.send_command(BackendCommand::LoadAgySteps {
                    conv_id: room_id,
                    run_id,
                    since: 0,
                    r#gen: String::new(),
                    tail: 200,
                });
            } else {
                s.open_overlay(Overlay::AgyRuns);
                s.send_command(BackendCommand::LoadAgyRuns { conv_id: room_id });
            }
        })
        .keyboard_button()
        .px(7.0)
        .gap(5.0)
        .radius(t.r_pill);

    if is_active {
        pill = pill
            .fill(t.brand_soft)
            .hover(t.brand.alpha(0.22))
            .border(Some(t.brand.alpha(0.38)))
            .part(Part::Dot(5.5, t.brand))
            .part(Part::Text(label, k.ty.small_medium.mono(), t.brand));
    } else {
        pill = pill
            .hover(k.c.hover)
            .part(Part::Text(label, k.ty.small.mono(), t.muted));
    }
    Some(pill)
}

fn ask_someone_pill(
    room_id: ConversationId,
    questions: &[AskSomeoneQuestion],
    k: &Kit,
    t: &PocketTokens,
) -> Option<Pill> {
    if questions.is_empty() {
        return None;
    }

    let mut unread_answers = 0usize;
    let mut drafts = 0usize;
    let mut sent = 0usize;

    for q in questions {
        let st = q.status.trim().to_ascii_lowercase();
        let has_answer = q.answer.is_some() || st == "answered";
        if has_answer && !q.used {
            unread_answers += 1;
        } else if st == "draft" || (!has_answer && q.link.is_none() && st.is_empty()) {
            drafts += 1;
        } else if !has_answer {
            sent += 1;
        }
    }

    let (label, fg, bg, border) = if unread_answers > 0 {
        (
            format!("{unread_answers} ans"),
            t.brand,
            t.brand_soft,
            Some(t.brand.alpha(0.38)),
        )
    } else if drafts > 0 {
        (
            format!("{drafts} q"),
            t.body,
            t.card_raised,
            Some(t.hair_strong),
        )
    } else if sent > 0 {
        (format!("{sent} out"), t.muted, Color::TRANSPARENT, None)
    } else {
        return None;
    };

    let style = if unread_answers > 0 {
        k.ty.small_medium.mono()
    } else {
        k.ty.small.mono()
    };
    Some(
        Pill::new("status-ask-someone-pill", t)
            .button(
                format!("{label}: Ask Someone questions"),
                "Open Ask Someone questions & answers",
                move |s: &mut DesktopState| {
                    s.open_overlay(Overlay::AskSomeone);
                    s.send_command(BackendCommand::LoadAskSomeone { conv_id: room_id });
                },
            )
            .keyboard_button()
            .px(7.0)
            .gap(4.0)
            .radius(t.r_pill)
            .fill(bg)
            .hover(if unread_answers > 0 {
                t.brand.alpha(0.22)
            } else {
                k.c.hover
            })
            .border(border)
            .part(Part::Text(label, style, fg)),
    )
}

/// The Gondolin sandbox that owns `room`, if the current user can access Sandbox and
/// `sandbox_ui.data` maps `room.header.id` to a known sandbox (`gondolin/index.js:94-114`).
pub(super) fn active_room_sandbox<'a>(
    s: &'a DesktopState,
    room: &RoomState,
) -> Option<&'a GondolinSandbox> {
    if !crate::ui::sheets_sandbox::sandbox_available(s) {
        return None;
    }
    let data = s.sandbox_ui.data.as_ref()?;
    let cid = room.header.id.to_string();
    let sandbox_id = data.sandbox_by_conversation.get(&cid)?;
    data.sandboxes.iter().find(|sb| sb.id == *sandbox_id)
}

fn sandbox_pill(
    s: &DesktopState,
    room: &RoomState,
    k: &Kit,
    t: &PocketTokens,
    form: Form,
) -> Option<Pill> {
    let sb = active_room_sandbox(s, room)?;
    let state = sb.state.trim();
    let full = if state.is_empty() {
        "Sandbox".to_string()
    } else {
        format!("Sandbox · {state}")
    };
    let shown = if form.short(Short::Sandbox) {
        "Sandbox".to_string()
    } else {
        full
    };
    let name = if form.short(Short::Sandbox) && !state.is_empty() {
        format!("Sandbox: Gondolin sandbox ({state})")
    } else {
        format!("{shown}: Gondolin sandbox")
    };
    let help = format!("Gondolin sandbox {}. Review or apply changes.", sb.id);
    let (fg, bg, hover, border) = match state {
        "running" => (t.ok, t.ok_soft, t.ok.alpha(0.20), Some(t.ok.alpha(0.38))),
        "starting" => (
            t.brand,
            t.brand_soft,
            t.brand.alpha(0.22),
            Some(t.brand.alpha(0.38)),
        ),
        _ => (t.muted, t.card, k.c.hover, Some(t.hair_strong)),
    };
    let sandbox_id = sb.id.clone();

    Some(
        Pill::new("status-sandbox-pill", t)
            .button(name, help, move |st: &mut DesktopState| {
                crate::ui::sheets_sandbox::open_sandbox_diff(st, sandbox_id.clone());
            })
            .keyboard_button()
            .px(7.0)
            .gap(5.0)
            .radius(t.r_pill)
            .fill(bg)
            .hover(hover)
            .border(border)
            .part(Part::Icon(
                &crate::ui::sheets_sandbox::SANDBOX_ICON,
                11.5,
                fg,
            ))
            .part(Part::Text(shown, k.ty.small_medium, fg)),
    )
}

fn people_pill(r: &RoomState, k: &Kit, t: &PocketTokens, form: Form) -> Option<Pill> {
    let count = r.presence.len();
    if count < 2 {
        return None;
    }
    let label = if form.short(Short::Here) {
        count.to_string()
    } else {
        format!("{count} here")
    };
    Some(
        Pill::new("status-people", t)
            .button(
                if form.short(Short::Here) {
                    format!("{count} people in session")
                } else {
                    format!("{count} here: people in session")
                },
                "Open People & side chat",
                |s: &mut DesktopState| s.open_inspector(InspectorTab::People),
            )
            .keyboard_button()
            .px(6.0)
            .gap(5.0)
            .radius(t.r_pill)
            .hover(k.c.hover)
            .part(Part::Icon(&icons::USERS, 11.5, t.link))
            .part(Part::Text(label, k.ty.small_medium, t.muted)),
    )
}

fn cache_readout(r: &RoomState, k: &Kit, t: &PocketTokens) -> Option<Pill> {
    let rate = r.stats.cache_rate.filter(|v| v.is_finite() && *v >= 0.0)?;
    let pct = if rate <= 1.0 { rate * 100.0 } else { rate };
    Some(Pill::new("status-cache", t).part(Part::readout(
        format!("cache {:.0}%", pct.clamp(0.0, 100.0).round()),
        "cache 100%",
        k.ty.small.mono(),
        t.muted,
    )))
}

fn usage_status_pill(
    s: &DesktopState,
    room: Option<&RoomState>,
    snap: &UsageSnapshot,
    k: &Kit,
    t: &PocketTokens,
    form: Form,
) -> Option<Pill> {
    use crate::ui::usage_view::{
        ProviderUsageState, can_show_in_status_line, provider_display_name, provider_view,
        usage_server_now_ms, usage_summary, window_percent_used,
    };

    let cm = room?.agent.model.as_ref()?;
    let prov = snap.providers.iter().find(|p| p.id == cm.provider)?;
    let now_ms = usage_server_now_ms(s, snap);
    let view = provider_view(prov, now_ms, Some(&cm.model_id));
    if !can_show_in_status_line(&view, now_ms) {
        return None;
    }

    let prov_name = provider_display_name(prov);

    let Some(sum) = usage_summary(&view, now_ms) else {
        // Refreshable subscription with no live numbers yet (`no-data` or `reset`):
        // show a compact check button that opens Usage and fetches on demand (`web/status-line.js`).
        let is_reset = view.state == ProviderUsageState::Reset;
        let shown = if is_reset { "Reset" } else { "Usage" };
        let aria = if is_reset {
            format!("Reset: {prov_name} usage window reset. Click to check latest usage.")
        } else {
            format!("Usage: {prov_name} usage. Click to check latest usage.")
        };
        return Some(
            Pill::new("status-usage-pill", t)
                .button(
                    aria.clone(),
                    aria,
                    |s: &mut DesktopState| s.run_named_action("usage-spend"),
                )
                .keyboard_button()
                .px(6.0)
                .gap(4.0)
                .radius(t.r_pill)
                .fill(Color::TRANSPARENT)
                .hover(k.c.hover)
                .part(Part::Icon(&icons::GAUGE, 12.0, t.muted))
                .part(Part::Text(shown.to_string(), k.ty.small.mono(), t.muted)),
        );
    };

    if view.state == ProviderUsageState::Limited {
        let shown = sum.text.clone();
        return Some(
            Pill::new("status-usage-pill", t)
                .button(
                    format!("{shown}: {}", sum.aria),
                    sum.aria,
                    |s: &mut DesktopState| s.run_named_action("usage-spend"),
                )
                .keyboard_button()
                .px(6.0)
                .gap(4.0)
                .radius(t.r_pill)
                .fill(t.err_soft)
                .hover(k.c.hover)
                .border(Some(t.err.alpha(0.38)))
                .part(Part::Icon(&icons::CLOCK, 12.0, t.err))
                .part(Part::Text(shown, k.ty.small_medium.mono(), t.err)),
        );
    }

    let win = view.window?;
    let is_low = view.state == ProviderUsageState::Low;

    let (fg, bg, border, icon, style) = if is_low {
        (
            t.warn,
            t.warn_soft,
            Some(t.warn.alpha(0.35)),
            &icons::ALERT,
            k.ty.small_medium.mono(),
        )
    } else {
        (
            t.muted,
            Color::TRANSPARENT,
            None,
            &icons::GAUGE,
            k.ty.small.mono(),
        )
    };

    let low_prefix = if is_low { "Low " } else { "" };
    let (shown, sample) = if let Some(pct) = window_percent_used(win) {
        let tag = win.tag.trim();
        let label = |pct: &str| {
            if form.short(Short::Used) {
                format!("{low_prefix}{pct}")
            } else if form.short(Short::Window) || tag.is_empty() {
                format!("{low_prefix}{pct} used")
            } else {
                format!("{low_prefix}{tag} {pct} used")
            }
        };
        (label(&pct), label("100%"))
    } else {
        (format!("{low_prefix}{}", sum.text), String::new())
    };

    Some(
        Pill::new("status-usage-pill", t)
            .button(
                format!("{shown}: {}", sum.aria),
                sum.aria,
                |s: &mut DesktopState| s.run_named_action("usage-spend"),
            )
            .keyboard_button()
            .px(6.0)
            .gap(4.0)
            .radius(t.r_pill)
            .fill(bg)
            .hover(k.c.hover)
            .border(border)
            .part(Part::Icon(icon, 12.0, fg))
            .part(Part::readout(shown, &sample, style, fg)),
    )
}

fn spend_pill(s: &DesktopState, r: &RoomState, k: &Kit, t: &PocketTokens) -> Option<Pill> {
    let spent = r.header.spend.spent.max(r.stats.cost);
    let budget = r
        .header
        .spend
        .budget
        .or_else(|| s.app.active_session_item().and_then(|item| item.budget));
    if spent <= 0.0 && !budget.is_some_and(|b| b > 0.0) {
        return None;
    }

    let (spend_text, sample, color) = match budget {
        Some(b) if b > 0.0 => {
            let col = if spent >= b {
                t.err
            } else if spent >= b * 0.8 {
                t.warn
            } else {
                t.text
            };
            let limit = format_usd(b);
            (
                format!("{}/{limit}", format_usd(spent)),
                format!("$99.99/{limit}"),
                col,
            )
        }
        _ => (format_usd(spent), "$99.99".to_string(), t.text),
    };

    Some(
        Pill::new("status-spend", t)
            .button(
                format!("{spend_text}: session spend"),
                "View session spend, budgets & provider usage",
                |s: &mut DesktopState| s.run_named_action("usage-spend"),
            )
            .keyboard_button()
            .px(6.0)
            .hover(k.c.hover)
            .part(Part::readout(
                spend_text, &sample, k.ty.small_medium.mono(), color,
            )),
    )
}

fn background_jobs_pill(
    s: &DesktopState,
    room: &RoomState,
    k: &Kit,
    t: &PocketTokens,
    form: Form,
) -> Option<Pill> {
    // Only the open sheet refreshes the task list. A cached running row can outlive its job.
    let session = s.app.active_session_item();
    let (active, running) = if let Some(item) = session
        && (s.app.active_modal != Some(ActiveModal::Background) || room.background.is_empty())
    {
        // The session total already includes queued commands.
        let total = item.background.unwrap_or(0);
        let queued = item.background_queued.unwrap_or(0);
        (total.max(queued) as usize, total > queued)
    } else {
        let mut active = 0;
        let mut running = false;
        for job in &room.background {
            let queued = job.queued || job.status.eq_ignore_ascii_case("queued");
            let started = job.status.eq_ignore_ascii_case("running");
            if queued || started || job.status.eq_ignore_ascii_case("starting") {
                active += 1;
            }
            running |= started && !queued;
        }
        (active, running)
    };

    let display_count = if active > 0 {
        active
    } else {
        room.background.len()
    };

    if display_count == 0 {
        return None;
    }

    let label = if display_count == 1 {
        "1 job".to_string()
    } else {
        format!("{display_count} jobs")
    };
    let shown = if form.short(Short::Words) {
        display_count.to_string()
    } else {
        label.clone()
    };

    Some(
        Pill::new("status-jobs-pill", t)
            .button(
                format!("{label} in the background"),
                "Inspect and control background jobs",
                |s: &mut DesktopState| s.run_named_action("background"),
            )
            .keyboard_button()
            .px(8.0)
            .gap(5.0)
            .radius(t.r_pill)
            .fill(t.card)
            .hover(k.c.hover)
            .border(Some(t.hair_strong))
            .part(if running {
                Part::Pulse("status-jobs-pulse", 6.0, t.brand)
            } else {
                Part::Icon(&icons::TERMINAL, 11.5, t.muted)
            })
            .part(Part::Text(
                shown,
                k.ty.small_medium.mono(),
                if running { t.body } else { t.muted },
            )),
    )
}

fn schedules_pill(room: &RoomState, k: &Kit, t: &PocketTokens, form: Form) -> Option<Pill> {
    let active_count = room
        .schedules
        .iter()
        .filter(|item| {
            item.paused
                .as_ref()
                .is_none_or(|v| v.is_null() || v.as_bool() == Some(false))
        })
        .count();

    if active_count == 0 {
        return None;
    }

    let shown = if form.short(Short::Words) {
        active_count.to_string()
    } else {
        format!("{active_count} sched")
    };
    let name = if form.short(Short::Words) {
        format!("{active_count} active scheduled message(s)")
    } else {
        format!("{shown}: active scheduled messages")
    };
    Some(
        Pill::new("status-schedules-pill", t)
            .button(
                name,
                "Manage scheduled prompts for this session",
                |s: &mut DesktopState| s.run_named_action("schedules"),
            )
            .keyboard_button()
            .px(7.0)
            .gap(5.0)
            .radius(t.r_pill)
            .fill(t.card)
            .hover(k.c.hover)
            .border(Some(t.hair))
            .part(Part::Icon(&icons::CLOCK, 11.5, t.muted))
            .part(Part::Text(shown, k.ty.small_medium.mono(), t.muted)),
    )
}

fn guard_pill(s: &DesktopState, k: &Kit, t: &PocketTokens, form: Form) -> Option<Pill> {
    if !s.app.guard.enabled && !s.app.guard.available {
        return None;
    }

    let state = s.app.guard.display_state();
    let (label, fg, bg, border) = match state {
        GuardDisplayState::Active => ("guard active", t.ok, t.ok_soft, t.ok.alpha(0.35)),
        GuardDisplayState::Failed => ("guard failed", t.err, t.err_soft, t.err.alpha(0.35)),
        GuardDisplayState::Off => (
            "guard off",
            t.warn.alpha(0.85),
            t.warn.alpha(0.08),
            t.warn.alpha(0.28),
        ),
    };

    let mut pill = Pill::new("status-guard", t)
        .button(
            format!("{label}: guard status"),
            "Configure safety guard & extensions",
            |s: &mut DesktopState| s.run_named_action("extensions"),
        )
        .keyboard_button()
        .px(8.0)
        .gap(5.0)
        .radius(t.r_pill)
        .fill(bg)
        .hover(match state {
            GuardDisplayState::Active => t.ok.alpha(0.20),
            GuardDisplayState::Failed => t.err.alpha(0.20),
            GuardDisplayState::Off => t.warn.alpha(0.16),
        })
        .border(Some(border))
        .part(Part::Icon(&icons::SHIELD, 12.0, fg));
    if !form.short(Short::Guard) {
        pill = pill.part(Part::Text(label.into(), k.ty.small_medium, fg));
    }
    Some(pill)
}

fn shortcuts_button(t: &PocketTokens) -> Pill {
    let mut pill = Pill::new("status-shortcuts", t)
        .button(
            "Keyboard shortcuts",
            format!("Show keyboard shortcuts ({})", icons::mod_chord("/")),
            |s: &mut DesktopState| s.open_overlay(Overlay::Shortcuts),
        )
        .keyboard_button()
        .radius(MIN_HIT / 2.0)
        .part(Part::Icon(&icons::HELP, 13.0, t.muted));
    pill.square = Some(MIN_HIT);
    pill
}

// ---------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------

pub(super) fn is_agy_run_active(run: &AgyRunSummary) -> bool {
    let st = run.status.trim().to_ascii_lowercase();
    if matches!(
        st.as_str(),
        "running" | "queued" | "starting" | "pending" | "active"
    ) {
        return true;
    }
    if matches!(
        st.as_str(),
        "done"
            | "finished"
            | "completed"
            | "failed"
            | "error"
            | "stopped"
            | "cancelled"
            | "canceled"
    ) {
        return false;
    }
    run.ended_at.is_none() && run.outcome.trim().is_empty()
}

fn format_perf_readout(ttft_ms: Option<u64>, tps: Option<f64>) -> Option<(String, &'static str)> {
    let ttft_str = ttft_ms.filter(|&ms| ms > 0).map(|ms| {
        if ms >= 1000 {
            format!("{:.1}s", ms as f64 / 1000.0)
        } else {
            format!("{ms}ms")
        }
    });
    let tps_str = tps
        .filter(|v| v.is_finite() && *v > 0.0)
        .map(|v| format!("{:.0} t/s", v.round()));

    match (ttft_str, tps_str) {
        (Some(a), Some(b)) => Some((format!("{a} · {b}"), "999ms · 999 t/s")),
        (Some(a), None) => Some((a, "999ms")),
        (None, Some(b)) => Some((b, "999 t/s")),
        (None, None) => None,
    }
}

fn format_usd(amount: f64) -> String {
    if amount > 0.0 && amount < 0.01 {
        format!("${amount:.3}")
    } else {
        format!("${amount:.2}")
    }
}

fn display_host(url: &str) -> String {
    let trimmed = url.trim().trim_end_matches('/');
    let without_scheme = trimmed
        .strip_prefix("https://")
        .or_else(|| trimmed.strip_prefix("http://"))
        .unwrap_or(trimmed);
    if without_scheme.is_empty() {
        "local server".to_string()
    } else {
        without_scheme.to_string()
    }
}

fn format_compact_tokens(tokens: u64) -> String {
    if tokens >= 1_000_000 {
        format!("{:.1}M tok", tokens as f64 / 1_000_000.0)
    } else if tokens >= 1_000 {
        format!("{:.1}k tok", tokens as f64 / 1_000.0)
    } else {
        format!("{tokens} tok")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::text_flow::check::horizontal_overflows;
    use rune::{Cx, Env, Runtime};
    use serde_json::{from_value, json};

    const HOST: &str = "127.0.0.2:41234";

    /// A session with every item of the line: the widest line there is.
    fn busy_state() -> DesktopState {
        let mut st = DesktopState::new_with_demo(None, None, true);
        st.apply_scene("chat");
        st.app.demo_mode = false;
        st.app.connection = ConnectionStatus::Connected {
            url: format!("http://{HOST}"),
        };
        st.app.guard.available = true;
        st.app.guard.enabled = false;
        st.app.usage_snapshot = Some(
            from_value(json!({
                "at": 1,
                "providers": [{"id": "anthropic", "name": "Anthropic",
                    "windows": [{"tag": "5h", "label": "5 hours", "left": 58}]}]
            }))
            .expect("usage"),
        );
        let room = st.app.rooms.get_mut(&101).expect("demo room 101");
        room.agent.context_window = Some(200_000);
        room.stats.context_tokens = Some(84_000);
        room.stats.ttft_ms = Some(1100);
        room.stats.tokens_per_sec = Some(64.0);
        room.stats.cache_rate = Some(0.61);
        room.header.spend.spent = 12.4;
        room.header.spend.budget = Some(50.0);
        room.presence = from_value(json!([
            {"id": "a", "name": "Owner"}, {"id": "b", "name": "Alex"}, {"id": "c", "name": "Sam"}
        ]))
        .expect("presence");
        room.background = from_value(json!([
            {"id": "1", "status": "running"}, {"id": "2", "status": "running"},
            {"id": "3", "status": "running"}, {"id": "4", "status": "running"}
        ]))
        .expect("background");
        room.schedules = from_value(json!([{"id": "s1"}, {"id": "s2"}])).expect("schedules");
        room.agy_runs = from_value(json!([{"id": "r1", "status": "running"}])).expect("agy");
        room.ask_someone_questions =
            from_value(json!([{"id": "q1", "status": "answered", "answer": "yes"}])).expect("ask");
        st.app.user.role = "owner".into();
        st.sandbox_ui.data = Some(sandbox_status_for(101, "sb-busy", "running"));
        st.app.active_session = Some(101);
        st
    }

    fn line_only(s: &DesktopState, _: &mut Cx<DesktopState>) -> El {
        let k = crate::theme_kit::build_kit_cached_for_state(s);
        col()
            .key("test-root")
            .w_full()
            .child(render_status_line(s, s.app.active_room(), &k))
    }

    fn run(
        st: DesktopState,
        view: fn(&DesktopState, &mut Cx<DesktopState>) -> El,
        viewport: (f32, f32),
    ) -> Runtime<DesktopState> {
        let mut rt = Runtime::new(st, view, viewport, Env::new(true, 1.0));
        for step in 0..4 {
            rt.frame(step as f64 * 0.5);
        }
        rt
    }

    fn live(rt: &Runtime<DesktopState>) -> Vec<rune::runtime::ElementInfo> {
        rt.elements().into_iter().filter(|e| !e.exiting).collect()
    }

    fn rect(rt: &Runtime<DesktopState>, key: &str) -> Option<[f32; 4]> {
        live(rt)
            .into_iter()
            .find(|e| e.key.as_deref() == Some(key))
            .map(|e| e.rect)
    }

    #[test]
    fn queued_jobs_count_once_and_only_running_jobs_pulse() {
        let mut st = busy_state();
        let cid = st.app.active_session.unwrap();
        let room = st.app.rooms.get_mut(&cid).unwrap();
        room.live = Default::default();
        room.background.truncate(2);
        room.background[0].queued = true;
        room.background[1].queued = true;
        let session = st.app.sessions.iter_mut().find(|s| s.id == cid).unwrap();
        session.background = Some(2);
        session.background_queued = Some(2);
        let mut rt = run(st, line_only, (1600.0, 120.0));
        let check = |rt: &Runtime<DesktopState>, running| {
            assert!(live(rt).iter().any(|e| {
                e.key.as_deref() == Some("status-jobs-pill")
                    && e.label.as_deref() == Some("2 jobs in the background")
            }));
            assert_eq!(rect(rt, "status-jobs-pulse").is_some(), running);
        };
        check(&rt, false);
        rt.update(|s, _| {
            s.app
                .sessions
                .iter_mut()
                .find(|s| s.id == cid)
                .unwrap()
                .background_queued = Some(1);
        });
        rt.frame(0.1);
        check(&rt, true);

        // The sheet sees queued rows even when the wire status says running.
        let before =
            crate::ui::memo_versions::status_version(&rt.state, rt.state.app.active_room());
        rt.update(|s, _| s.app.active_modal = Some(ActiveModal::Background));
        rt.frame(0.1);
        assert_ne!(
            before,
            crate::ui::memo_versions::status_version(&rt.state, rt.state.app.active_room())
        );
        check(&rt, false);
        rt.update(|s, _| s.app.rooms.get_mut(&cid).unwrap().background[1].queued = false);
        rt.frame(0.1);
        check(&rt, true);

        // The server omits both counts at zero. The closed sheet still has a stale running row.
        rt.update(|s, tx| {
            s.app.active_modal = None;
            let item = s.app.sessions.iter_mut().find(|s| s.id == cid).unwrap();
            item.background = None;
            item.background_queued = None;
            crate::poll(s, 2.5, tx);
        });
        for _ in 0..12 {
            rt.frame(0.1);
        }
        check(&rt, false);
        assert!(rt.next_wake().is_none_or(|w| w.as_secs_f64() > 0.25));
    }

    /// The slots the line shows, and checks that each item is whole and inside the bar.
    fn check_line(rt: &Runtime<DesktopState>, label: &str) -> Vec<Slot> {
        let bar = rect(rt, BAR_KEY).unwrap_or_else(|| panic!("{label}: no status line"));
        let st = &rt.state;
        let k = crate::theme_kit::build_kit_cached_for_state(st);
        let t = *k.ext::<PocketTokens>();
        let room = st.app.active_room();

        // The items that the fit chose for this width, with their whole widths.
        let (_, items) = fit(st, room, &k, &t, (bar[2] * 2.0).round() / 2.0);

        let right_edge = bar[0] + bar[2] - BAR_PAD_X;
        let mut slots = Vec::new();
        for (slot, item) in &items {
            let r = rect(rt, item.key)
                .unwrap_or_else(|| panic!("{label}: item {:?} is not drawn", item.key));
            assert!(
                r[2] + 0.5 >= item.width(),
                "{label}: {} is {:.1} pt wide, narrower than its {:.1} pt",
                item.key,
                r[2],
                item.width()
            );
            assert!(
                r[0] >= bar[0] + BAR_PAD_X - 0.5 && r[0] + r[2] <= right_edge + 0.5,
                "{label}: {} at {:?} is outside the bar {:?}",
                item.key,
                r,
                bar
            );
            // The accessible name starts with the visible text (WCAG 2.5.3, label in name).
            let visible: Vec<&str> = item
                .parts
                .iter()
                .filter_map(|p| match p {
                    Part::Text(s, ..) | Part::Readout(s, ..) => Some(s.as_str()),
                    _ => None,
                })
                .collect();
            if let Some(action) = &item.action
                && !visible.is_empty()
            {
                let visible = visible.join(" ");
                assert!(
                    action.label.starts_with(&visible),
                    "{label}: name {:?} of {} does not start with {visible:?}",
                    action.label,
                    item.key
                );
            }
            slots.push(*slot);
        }

        // Every element of the line, text included, is inside the bar.
        let all = rt.elements();
        let in_bar = |mut idx: Option<usize>| {
            while let Some(i) = idx {
                if all[i].key.as_deref() == Some(BAR_KEY) {
                    return true;
                }
                idx = all[i].parent;
            }
            false
        };
        for e in all.iter().filter(|e| !e.exiting && e.rect[2] > 0.0) {
            if e.key.as_deref() != Some(BAR_KEY) && in_bar(e.parent) {
                assert!(
                    e.rect[0] >= bar[0] - 0.5 && e.rect[0] + e.rect[2] <= bar[0] + bar[2] + 0.5,
                    "{label}: {:?} {:?} runs past the bar",
                    e.key,
                    e.text
                );
            }
        }
        slots
    }

    fn priority(slot: Slot) -> usize {
        MOVES
            .iter()
            .position(|m| *m == Move::Drop(slot))
            .unwrap_or(usize::MAX)
    }

    #[test]
    fn enlarged_status_pills_fit_their_line_height() {
        let mut st = busy_state();
        st.app.font_size = 28.0;
        let rt = run(st, line_only, (3200.0, 120.0));
        let k = crate::theme_kit::build_kit_cached_for_state(&rt.state);
        let pill = rect(&rt, "status-perf").unwrap();
        let bar = rect(&rt, BAR_KEY).unwrap();
        assert!(pill[3] >= k.ty.small.line_height);
        assert!(bar[3] >= pill[3]);
    }

    #[test]
    fn numeric_reservations_never_cost_a_form_or_pill() {
        let rt = run(busy_state(), line_only, (1800.0, 120.0));
        let st = &rt.state;
        let k = crate::theme_kit::build_kit_cached_for_state(st);
        let t = k.ext::<PocketTokens>();
        let room = st.app.active_room();
        let natural = build_items(st, room, &k, &t, Form::FULL);
        let available = line_width(&natural, Form::FULL);
        let (form, items) = fit(st, room, &k, &t, available);
        assert_eq!(form, Form::FULL);
        assert_eq!(line_width(&items, form), available);
        let (_, wide) = fit(st, room, &k, &t, available + 200.0);
        assert!(line_width(&wide, form) > available);
    }

    #[test]
    fn numeric_updates_move_the_fill_without_moving_neighboring_pills() {
        let mut rt = run(busy_state(), line_only, (1800.0, 120.0));
        let keys = [
            "status-context-meter",
            "status-perf",
            "status-cache",
            "status-usage-pill",
            "status-spend",
        ];
        let before = keys.map(|key| rect(&rt, key).unwrap());
        let fill = |rt: &Runtime<DesktopState>| rect(rt, "status-context-fill").unwrap()[2];
        let start = fill(&rt);
        rt.update(|s, tx| {
            let room = s.app.rooms.get_mut(&101).unwrap();
            room.stats.context_tokens = Some(200_000);
            room.stats.cache_rate = Some(0.09);
            room.stats.tokens_per_sec = Some(9.0);
            room.header.spend.spent = 9.0;
            room.stats.cost = 0.0;
            s.app.usage_snapshot.as_mut().unwrap().providers[0].windows[0].left = Some(92);
            tx.animated();
        });
        rt.frame(0.0);
        rt.frame(0.04);
        let mid = fill(&rt);
        rt.frame(0.2);
        assert!(start < mid && mid < fill(&rt));
        assert_eq!(before, keys.map(|key| rect(&rt, key).unwrap()));
        check_line(&rt, "updated readouts");
    }

    #[test]
    fn narrow_line_drops_whole_items_by_priority() {
        let mut shown_before: Option<Vec<Slot>> = None;
        for width in [320.0, 480.0, 640.0, 900.0, 1400.0] {
            let rt = run(busy_state(), line_only, (width, 120.0));
            let label = format!("{width} pt");
            let shown = check_line(&rt, &label);

            assert!(shown.contains(&Slot::Connection), "{label}: no connection");
            assert!(shown.contains(&Slot::Context), "{label}: no context");

            // A dropped item goes with every item of lower priority.
            for slot in &shown {
                for gone in MOVES.iter().filter_map(|m| match m {
                    Move::Drop(s) if !shown.contains(s) => Some(*s),
                    _ => None,
                }) {
                    assert!(
                        priority(gone) < priority(*slot),
                        "{label}: {gone:?} dropped but {slot:?} kept"
                    );
                }
            }

            // A wider line shows at least what a narrower one shows.
            if let Some(before) = &shown_before {
                for slot in before {
                    assert!(
                        shown.contains(slot),
                        "{label}: {slot:?} shows only narrower"
                    );
                }
            }
            shown_before = Some(shown);
        }

        let rt = run(busy_state(), line_only, (1400.0, 120.0));
        let elements = live(&rt);
        for whole in [
            HOST,
            "context",
            "42%",
            "5h 42% used",
            "4 jobs",
            "2 sched",
            "guard off",
        ] {
            assert!(
                elements.iter().any(|e| e.text.as_deref() == Some(whole)),
                "wide line lacks {whole:?}"
            );
        }
    }

    #[test]
    fn narrow_line_never_cuts_the_host() {
        for width in [320.0, 360.0, 400.0, 480.0] {
            let rt = run(busy_state(), line_only, (width, 120.0));
            for e in live(&rt) {
                if let Some(text) = e.text.as_deref()
                    && text.starts_with("127.")
                {
                    assert_eq!(text, HOST, "{width} pt: the host is cut");
                }
            }
        }
    }

    #[test]
    fn status_line_fits_the_window_with_an_inspector_open() {
        for (size, inspector) in [((1280.0, 800.0), true), ((900.0, 700.0), false)] {
            let mut st = busy_state();
            if inspector {
                st.open_inspector(InspectorTab::Changes);
            }
            let rt = run(st, crate::ui::render_root, size);
            let label = format!("{size:?}, inspector {inspector}");
            let shown = check_line(&rt, &label);
            assert!(shown.contains(&Slot::Connection) && shown.contains(&Slot::Context));
            let over: Vec<String> = horizontal_overflows(&rt)
                .into_iter()
                .filter(|o| o.within(BAR_KEY))
                .map(|o| o.to_string())
                .collect();
            assert!(over.is_empty(), "{label}: {}", over.join("\n"));
        }
    }

    #[test]
    fn t37_x57_chat_scene_status_line_fits_at_900_1100_1280() {
        use crate::text_flow::check::{assert_no_horizontal_overflow, rect_of};

        let cases: &[(&str, (f32, f32), Option<InspectorTab>)] = &[
            ("chat 900x700", (900.0, 700.0), None),
            (
                "chat 900x700 changes",
                (900.0, 700.0),
                Some(InspectorTab::Changes),
            ),
            ("chat 1100x800", (1100.0, 800.0), None),
            (
                "chat 1100x800 changes",
                (1100.0, 800.0),
                Some(InspectorTab::Changes),
            ),
            (
                "chat 1280x800 changes docked",
                (1280.0, 800.0),
                Some(InspectorTab::Changes),
            ),
            (
                "chat 1280x800 people docked",
                (1280.0, 800.0),
                Some(InspectorTab::People),
            ),
            (
                "chat 1280x800 design docked",
                (1280.0, 800.0),
                Some(InspectorTab::Design),
            ),
        ];

        for &(label, size, inspector) in cases {
            let mut st = DesktopState::new_with_demo(None, None, true);
            st.apply_scene("chat");
            if let Some(tab) = inspector {
                st.open_inspector(tab);
            }
            let room = st.app.active_room().expect("demo chat active room");
            assert!(
                room.presence.len() >= 2 && room.context_percent().is_some(),
                "{label}: demo chat must have people and context data"
            );

            let rt = run(st, crate::ui::render_root, size);
            let shown = check_line(&rt, label);
            assert!(
                shown.contains(&Slot::Connection) && shown.contains(&Slot::Context),
                "{label}: connection and context stay visible"
            );
            assert_no_horizontal_overflow(&rt, BAR_KEY, label);

            let left = rect_of(&rt, "status-left");
            let right = rect_of(&rt, "status-right");
            let left_end = left[0] + left[2];
            assert!(
                left_end <= right[0] + 0.5,
                "{label}: status-left ({left:?}) overlaps status-right ({right:?})"
            );

            // No child of status-left ends past status-left.
            let all = rt.elements();
            let left_idx = all
                .iter()
                .position(|e| !e.exiting && e.key.as_deref() == Some("status-left"))
                .expect("status-left element");
            for child in all
                .iter()
                .filter(|e| !e.exiting && e.parent == Some(left_idx) && e.rect[2] > 0.0)
            {
                assert!(
                    child.rect[0] + child.rect[2] <= left_end + 0.5,
                    "{label}: child {:?} ({:?}) ends past status-left ({left:?})",
                    child.key,
                    child.rect
                );
            }
            for key in [
                "status-connection-pill",
                "status-context-meter",
                "status-people",
            ] {
                if let Some(r) = rect(&rt, key) {
                    assert!(
                        r[0] + r[2] <= left_end + 0.5,
                        "{label}: {key} ({r:?}) ends past status-left ({left:?})"
                    );
                }
            }
        }

        // Dynamic inspector docking at 1280x800: status line refits when the pane narrows.
        let mut st = DesktopState::new_with_demo(None, None, true);
        st.apply_scene("chat");
        let mut rt = run(st, crate::ui::render_root, (1280.0, 800.0));
        rt.state.open_inspector(InspectorTab::Changes);
        for step in 4..8 {
            rt.frame(step as f64 * 0.5);
        }
        check_line(&rt, "chat 1280x800 after docking inspector");
        assert_no_horizontal_overflow(&rt, BAR_KEY, "chat 1280x800 after docking inspector");
    }

    #[test]
    fn t37_x57_pill_widths_and_transition_boundaries_fit() {
        use crate::text_flow::check::assert_no_horizontal_overflow;

        // Every pill's estimated width matches its laid-out Rune width (including people,
        // context meter, and bordered pills).
        let rt_wide = run(busy_state(), line_only, (1400.0, 120.0));
        let k = crate::theme_kit::build_kit_cached_for_state(&rt_wide.state);
        let t = *k.ext::<PocketTokens>();
        let room = rt_wide.state.app.active_room();
        let (_, wide_items) = fit(&rt_wide.state, room, &k, &t, 1400.0);
        for (slot, item) in &wide_items {
            let r = rect(&rt_wide, item.key).expect("pill rect");
            let diff = (r[2] - item.width()).abs();
            assert!(
                diff <= 0.5,
                "{slot:?} ({}): estimated {:.2} pt vs laid out {:.2} pt",
                item.key,
                item.width(),
                r[2]
            );
        }

        // Collect every exact transition width along MOVES and test [w - 1, w, w + 1].
        let mut form = Form::FULL;
        let mut items = build_items(&rt_wide.state, room, &k, &t, form);
        let mut boundary_widths = vec![line_width(&items, form)];
        for step in MOVES {
            form = form.with(*step);
            items = build_items(&rt_wide.state, room, &k, &t, form);
            boundary_widths.push(line_width(&items, form));
        }
        boundary_widths.sort_by(f32::total_cmp);
        boundary_widths.dedup_by(|a, b| (*a - *b).abs() < 0.5);

        for bw in boundary_widths {
            for delta in [-1.0_f32, 0.0, 1.0] {
                let w = (bw + delta).max(200.0);
                let rt = run(busy_state(), line_only, (w, 120.0));
                let label = format!("boundary {w:.1} pt");
                check_line(&rt, &label);
                assert_no_horizontal_overflow(&rt, BAR_KEY, &label);
            }
        }

        // Large font scale, HiDPI scale, and non-windowed context tokens with docked inspector.
        for (label, font_size, scale, no_window) in [
            ("font 18 docked", 18.0_f32, 1.0_f32, false),
            ("hidpi 2x docked", 14.0, 2.0, false),
            ("tokens-only error docked", 14.0, 1.0, true),
        ] {
            let mut st = busy_state();
            st.app.font_size = font_size;
            if no_window {
                st.app.connection = ConnectionStatus::Error {
                    message: "TLS handshake failed with an exceptionally verbose server error"
                        .into(),
                };
                st.app
                    .rooms
                    .get_mut(&101)
                    .expect("demo room 101")
                    .agent
                    .context_window = None;
            }
            st.open_inspector(InspectorTab::Changes);
            let mut rt = Runtime::new(
                st,
                crate::ui::render_root,
                (1280.0, 800.0),
                Env::new(true, scale),
            );
            for step in 0..4 {
                rt.frame(step as f64 * 0.5);
            }
            check_line(&rt, label);
            assert_no_horizontal_overflow(&rt, BAR_KEY, label);
        }
    }

    /// X-136: when the app has never connected yet, the status line shows "Offline" (not
    /// "Reconnecting (n)…") with a keyboard-accessible "Reconnect" button that asks the worker to
    /// connect now.
    #[test]
    fn t58_x136_never_connected_shows_offline_with_reconnect_button() {
        use crate::text_flow::check::assert_no_horizontal_overflow;
        use tokio::sync::mpsc::unbounded_channel;

        let (tx, mut rx) = unbounded_channel();
        let mut st = DesktopState::new_with_demo(Some(tx), None, false);
        st.app.server_url = "http://127.0.0.2:9".into();
        st.app.server_token = "tok-a".into();
        st.app.connection_id = None;
        st.app.connection = ConnectionStatus::Reconnecting {
            url: "http://127.0.0.2:9".into(),
            attempt: 3,
            reason: "Connection refused".into(),
        };

        let mut rt = run(st, crate::ui::render_root, (1280.0, 800.0));
        check_line(&rt, "X-136 never connected");
        assert_no_horizontal_overflow(&rt, BAR_KEY, "X-136 never connected");

        let els = live(&rt);
        assert!(
            els.iter().any(|e| e.text.as_deref() == Some("Offline")),
            "X-136: never-connected status line must show Offline"
        );
        assert!(
            !els.iter()
                .any(|e| e.text.as_deref().is_some_and(|t| t.starts_with("Reconnecting"))),
            "X-136: never-connected status line must not show Reconnecting"
        );
        let btn = els
            .iter()
            .find(|e| e.key.as_deref() == Some("status-reconnect-btn"))
            .expect("X-136: status line must render status-reconnect-btn");
        assert_eq!(btn.role, "button", "X-136: Reconnect must have button role");
        assert!(btn.focusable, "X-136: Reconnect must be Tab focusable");
        assert!(
            btn.label
                .as_deref()
                .is_some_and(|l| l.starts_with("Reconnect")),
            "X-136: accessible name must start with Reconnect, got {:?}",
            btn.label
        );
        assert!(
            els.iter().any(|e| e.text.as_deref() == Some("Reconnect")),
            "X-136: Reconnect button text must be visible"
        );

        rt.click("status-reconnect-btn");
        rt.frame(2.5);

        let mut sent = Vec::new();
        while let Ok(cmd) = rx.try_recv() {
            sent.push(cmd);
        }
        assert!(
            sent.iter().any(|c| matches!(
                c,
                BackendCommand::App(pp_state::AppAction::Connect { url, token })
                    if url == "http://127.0.0.2:9" && token == "tok-a"
            )),
            "X-136: clicking Reconnect must ask the worker to connect now, got {sent:?}"
        );

        let a11y_issues: Vec<_> = rt
            .a11y_audit()
            .into_iter()
            .filter(|i| i.key.as_deref() == Some("status-reconnect-btn"))
            .collect();
        assert!(
            a11y_issues.is_empty(),
            "X-136: Reconnect button must pass a11y_audit, got {a11y_issues:?}"
        );
    }

    /// X-136: stopped retries (`Disconnected` and `Error`) show Offline with a Reconnect button
    /// reachable by Tab with the kit focus ring and activatable via Return and Space; empty server
    /// URL opens the Connect dialog instead of sending an empty address.
    #[test]
    fn t58_x136_stopped_retries_show_offline_and_reconnect_via_keyboard() {
        use rune::{Key, KeyEvent, Mods, PaintCommand};
        use tokio::sync::mpsc::unbounded_channel;

        let press_key = |rt: &mut Runtime<DesktopState>, key: Key, clock: &mut f64| {
            rt.key(KeyEvent {
                key,
                mods: Mods::NONE,
            });
            *clock += 0.1;
            rt.frame(*clock);
            *clock += 0.1;
            rt.frame(*clock);
        };

        for (label, status, key) in [
            ("Disconnected + Return", ConnectionStatus::Disconnected, Key::Enter),
            (
                "Error + Space",
                ConnectionStatus::Error {
                    message: "Connection refused".into(),
                },
                Key::Text(" ".into()),
            ),
        ] {
            let (tx, mut rx) = unbounded_channel();
            let mut st = DesktopState::new_with_demo(Some(tx), None, false);
            st.app.server_url = "http://127.0.0.2:4001".into();
            st.app.server_token = "tok-stop".into();
            st.app.connection = status;

            let kit_ring = crate::theme_kit::build_kit_cached_for_state(&st)
                .c
                .border_focus;
            let mut rt = run(st, line_only, (640.0, 120.0));
            check_line(&rt, label);

            let els = live(&rt);
            assert!(
                els.iter().any(|e| e.text.as_deref() == Some("Offline")),
                "{label}: expected Offline pill"
            );

            let mut clock = 3.0;
            let mut reached = false;
            for _ in 0..10 {
                press_key(&mut rt, Key::Tab, &mut clock);
                if rt.presented_focus_key() == Some("status-reconnect-btn") {
                    reached = true;
                    break;
                }
            }
            assert!(reached, "{label}: Tab must reach status-reconnect-btn");

            let snap = rt.frame_snapshot(clock);
            let has_ring = snap.snapshot.commands.iter().any(|cmd| {
                matches!(
                    cmd,
                    PaintCommand::Outline {
                        width,
                        offset,
                        color,
                        ..
                    } if (*width - 2.0).abs() < 0.05
                        && (*offset - 2.0).abs() < 0.05
                        && (color.r - kit_ring.r).abs() < 0.02
                        && (color.g - kit_ring.g).abs() < 0.02
                        && (color.b - kit_ring.b).abs() < 0.02
                )
            });
            assert!(has_ring, "{label}: focused Reconnect button must draw kit focus ring");

            press_key(&mut rt, key, &mut clock);
            let mut sent = Vec::new();
            while let Ok(cmd) = rx.try_recv() {
                sent.push(cmd);
            }
            assert!(
                sent.iter().any(|c| matches!(
                    c,
                    BackendCommand::App(pp_state::AppAction::Connect { url, token })
                        if url == "http://127.0.0.2:4001" && token == "tok-stop"
                )),
                "{label}: activating Reconnect via keyboard must send Connect, got {sent:?}"
            );
        }

        // No configured URL yet: clicking Reconnect opens the Connect dialog instead of sending "".
        let (tx, mut rx) = unbounded_channel();
        let mut st = DesktopState::new_with_demo(Some(tx), None, false);
        st.app.server_url.clear();
        st.app.connection = ConnectionStatus::Disconnected;
        let mut rt = run(st, line_only, (640.0, 120.0));
        rt.click("status-reconnect-btn");
        rt.frame(2.5);
        assert_eq!(
            rt.state.app.active_modal,
            Some(ActiveModal::Connect),
            "empty server URL must open Connect modal"
        );
        assert!(rx.try_recv().is_err(), "must not send Connect with empty URL");
    }

    /// X-136: a previously working connection that drops keeps "Reconnecting (n)…" AND offers the
    /// "Reconnect" button; narrow widths and docked inspector fit with zero overflow.
    #[test]
    fn t58_x136_working_reconnect_and_narrow_offline_fit_without_overflow() {
        use crate::text_flow::check::assert_no_horizontal_overflow;
        use tokio::sync::mpsc::unbounded_channel;

        let (tx, mut rx) = unbounded_channel();
        let mut st = DesktopState::new_with_demo(Some(tx), None, false);
        st.app.server_url = "http://127.0.0.1:4001".into();
        st.app
            .server_tokens
            .insert("http://127.0.0.1:4001".into(), "tok-remembered".into());
        st.app.connection_id = Some("conn-1".into());
        st.app.connection = ConnectionStatus::Reconnecting {
            url: "http://127.0.0.1:4001".into(),
            attempt: 2,
            reason: "The server closed the connection".into(),
        };

        let mut rt = run(st, line_only, (640.0, 120.0));
        check_line(&rt, "X-136 working reconnect");
        let els = live(&rt);
        assert!(
            els.iter()
                .any(|e| e.text.as_deref() == Some("Reconnecting (2)…")),
            "previously connected drop must still show Reconnecting (2)…"
        );
        assert!(
            els.iter()
                .any(|e| e.key.as_deref() == Some("status-reconnect-btn")),
            "reconnecting status line must offer Reconnect button"
        );
        rt.click("status-reconnect-btn");
        rt.frame(2.5);
        let mut sent = Vec::new();
        while let Ok(cmd) = rx.try_recv() {
            sent.push(cmd);
        }
        assert!(
            sent.iter().any(|c| matches!(
                c,
                BackendCommand::App(pp_state::AppAction::Connect { url, token })
                    if url == "http://127.0.0.1:4001" && token == "tok-remembered"
            )),
            "clicking Reconnect must reuse remembered origin token, got {sent:?}"
        );

        // Offline + Reconnect fits cleanly at narrow widths and docked inspector.
        for (label, size, inspector) in [
            ("offline 320x120", (320.0, 120.0), false),
            ("offline 900x700", (900.0, 700.0), false),
            ("offline 1280x800 docked", (1280.0, 800.0), true),
        ] {
            let mut st = busy_state();
            st.app.connection_id = None;
            st.app.connection = ConnectionStatus::Reconnecting {
                url: format!("http://{HOST}"),
                attempt: 1,
                reason: "Connection refused".into(),
            };
            if inspector {
                st.open_inspector(InspectorTab::Changes);
            }
            let view = if size.1 <= 200.0 {
                line_only
            } else {
                crate::ui::render_root
            };
            let rt = run(st, view, size);
            let shown = check_line(&rt, label);
            assert!(
                shown.contains(&Slot::Connection) && shown.contains(&Slot::Reconnect),
                "{label}: both Offline and Reconnect must stay visible"
            );
            assert_no_horizontal_overflow(&rt, BAR_KEY, label);
        }
    }

    #[inline(never)]
    fn sandbox_status_for(conv_id: ConversationId, sandbox_id: &str, state: &str) -> pp_protocol::types::GondolinStatus {
        let mut status = pp_protocol::types::GondolinStatus::default();
        status.sandboxes.push(pp_protocol::types::GondolinSandbox {
            id: sandbox_id.into(),
            name: "Feature Sandbox".into(),
            state: state.into(),
            ..Default::default()
        });
        status
            .sandbox_by_conversation
            .insert(conv_id.to_string(), sandbox_id.into());
        status
    }

    #[inline(never)]
    fn press_key_and_settle(rt: &mut Runtime<DesktopState>, key: rune::Key, clock: &mut f64) {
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
    fn assert_sandbox_pill_opens_diff_and_updates_memo() {
        use crate::text_flow::check::assert_no_horizontal_overflow;
        use rune::Key;
        use tokio::sync::mpsc::unbounded_channel;

        let (tx, mut rx) = unbounded_channel();
        let mut st = DesktopState::new_with_demo(Some(tx), None, true);
        st.apply_scene("chat");
        st.app.demo_mode = false;
        st.app.connection = ConnectionStatus::Connected {
            url: format!("http://{HOST}"),
        };
        st.app.user.role = "owner".into();
        let room_id = st.app.active_session.expect("demo chat active session");
        st.sandbox_ui.data = Some(sandbox_status_for(room_id, "sb-a1b2", "running"));

        let v_running = crate::ui::memo_versions::status_version(&st, st.app.active_room());
        let mut rt = run(st, crate::ui::render_root, (1280.0, 800.0));
        check_line(&rt, "X-238 running");
        assert_no_horizontal_overflow(&rt, BAR_KEY, "X-238 running");

        let els = live(&rt);
        let pill = els
            .iter()
            .find(|e| e.key.as_deref() == Some("status-sandbox-pill"))
            .expect("X-238: sandboxed session must show status-sandbox-pill");
        assert_eq!(pill.role, "button", "X-238: sandbox pill must have button role");
        assert!(pill.focusable, "X-238: sandbox pill must be Tab focusable");
        assert!(
            pill.label
                .as_deref()
                .is_some_and(|l| l.starts_with("Sandbox · running")),
            "X-238: accessible name must start with visible text, got {:?}",
            pill.label
        );
        assert!(
            els.iter().any(|e| e.text.as_deref() == Some("Sandbox · running")),
            "X-238: visible pill text must be 'Sandbox · running'"
        );
        let a11y_issues: Vec<_> = rt
            .a11y_audit()
            .into_iter()
            .filter(|i| i.key.as_deref() == Some("status-sandbox-pill"))
            .collect();
        assert!(
            a11y_issues.is_empty(),
            "X-238: sandbox pill must pass a11y_audit, got {a11y_issues:?}"
        );

        // Memo update: changing sandbox state repaints the memoized status line.
        rt.update(|s, _| {
            if let Some(sb) = s
                .sandbox_ui
                .data
                .as_mut()
                .and_then(|d| d.sandboxes.first_mut())
            {
                sb.state = "stopped".into();
            }
        });
        let v_stopped =
            crate::ui::memo_versions::status_version(&rt.state, rt.state.app.active_room());
        assert_ne!(
            v_stopped, v_running,
            "X-238: status_version must change when sandbox state changes"
        );
        rt.frame(2.5);
        rt.frame(3.0);
        let els = live(&rt);
        assert!(
            els.iter().any(|e| e.text.as_deref() == Some("Sandbox · stopped")),
            "X-238: memoized status line must update to 'Sandbox · stopped'"
        );

        // Empty state shows plain "Sandbox" without a dangling separator.
        rt.update(|s, _| {
            if let Some(sb) = s
                .sandbox_ui
                .data
                .as_mut()
                .and_then(|d| d.sandboxes.first_mut())
            {
                sb.state.clear();
            }
        });
        let v_empty =
            crate::ui::memo_versions::status_version(&rt.state, rt.state.app.active_room());
        assert_ne!(
            v_empty, v_stopped,
            "X-238: status_version must change when sandbox state clears"
        );
        rt.frame(3.5);
        rt.frame(4.0);
        let els = live(&rt);
        assert!(
            els.iter().any(|e| e.text.as_deref() == Some("Sandbox")),
            "X-238: empty sandbox state must show 'Sandbox'"
        );

        // Pointer press opens that sandbox's diff review and fetches its diff.
        while rx.try_recv().is_ok() {}
        rt.click("status-sandbox-pill");
        rt.frame(4.5);
        rt.frame(5.0);
        assert_eq!(
            rt.state.app.active_modal,
            Some(ActiveModal::Sandbox),
            "X-238: clicking sandbox pill must open Sandbox modal"
        );
        assert_eq!(
            rt.state.sandbox_ui.review_id.as_deref(),
            Some("sb-a1b2"),
            "X-238: clicking sandbox pill must open diff review for sb-a1b2"
        );
        let mut sent = Vec::new();
        while let Ok(cmd) = rx.try_recv() {
            sent.push(cmd);
        }
        assert!(
            sent.iter()
                .any(|c| matches!(c, BackendCommand::LoadSandboxDiff { id } if id == "sb-a1b2")),
            "X-238: clicking sandbox pill must request LoadSandboxDiff for sb-a1b2, got {sent:?}"
        );

        // Escape closes the diff modal and returns focus to the sandbox pill (X-195 / SH-02).
        let mut clock = 5.5;
        press_key_and_settle(&mut rt, Key::Escape, &mut clock);
        assert_eq!(rt.state.app.active_modal, None);
        assert_eq!(
            rt.presented_focus_key(),
            Some("status-sandbox-pill"),
            "X-238 / X-195: Escape must give focus back to status-sandbox-pill"
        );

        // Keyboard Return and Space on the focused pill open the diff review too.
        for (label, key) in [
            ("Return", Key::Enter),
            ("Space", Key::Text(" ".into())),
        ] {
            while rx.try_recv().is_ok() {}
            press_key_and_settle(&mut rt, key, &mut clock);
            assert_eq!(
                rt.state.app.active_modal,
                Some(ActiveModal::Sandbox),
                "X-238: {label} on sandbox pill must open Sandbox modal"
            );
            assert_eq!(
                rt.state.sandbox_ui.review_id.as_deref(),
                Some("sb-a1b2"),
                "X-238: {label} must target sb-a1b2"
            );
            let mut ksent = Vec::new();
            while let Ok(cmd) = rx.try_recv() {
                ksent.push(cmd);
            }
            assert!(
                ksent
                    .iter()
                    .any(|c| matches!(c, BackendCommand::LoadSandboxDiff { id } if id == "sb-a1b2")),
                "X-238: {label} must request LoadSandboxDiff, got {ksent:?}"
            );
            press_key_and_settle(&mut rt, Key::Escape, &mut clock);
            assert_eq!(rt.state.app.active_modal, None);
        }
    }

    #[inline(never)]
    fn assert_sandbox_pill_hidden_when_unmapped_or_non_owner() {
        let mut st = DesktopState::new_with_demo(None, None, true);
        st.apply_scene("chat");
        st.app.user.role = "owner".into();
        let room_id = st.app.active_session.expect("demo chat active session");
        // Mapped to a different session: active room has no sandbox pill.
        st.sandbox_ui.data = Some(sandbox_status_for(room_id + 999, "sb-other", "running"));

        let mut rt = run(st, crate::ui::render_root, (1280.0, 800.0));
        assert!(
            !live(&rt)
                .iter()
                .any(|e| e.key.as_deref() == Some("status-sandbox-pill")),
            "X-238: non-sandboxed session must not show status-sandbox-pill"
        );

        // Mapped to the active room, but user is not owner: pill stays hidden.
        rt.update(|s, _| {
            s.app.user.role = "member".into();
            s.sandbox_ui.data = Some(sandbox_status_for(room_id, "sb-a1b2", "running"));
        });
        rt.frame(2.5);
        rt.frame(3.0);
        assert!(
            !live(&rt)
                .iter()
                .any(|e| e.key.as_deref() == Some("status-sandbox-pill")),
            "X-238: non-owner must not see status-sandbox-pill"
        );

        // Switching back to owner repaints via status_version and reveals the pill.
        let v_member =
            crate::ui::memo_versions::status_version(&rt.state, rt.state.app.active_room());
        rt.update(|s, _| s.app.user.role = "owner".into());
        let v_owner =
            crate::ui::memo_versions::status_version(&rt.state, rt.state.app.active_room());
        assert_ne!(
            v_owner, v_member,
            "X-238: status_version must update when owner role makes sandbox pill visible"
        );
        rt.frame(3.5);
        rt.frame(4.0);
        assert!(
            live(&rt)
                .iter()
                .any(|e| e.key.as_deref() == Some("status-sandbox-pill")),
            "X-238: owner role must reveal status-sandbox-pill"
        );
    }

    #[inline(never)]
    fn assert_sandbox_pill_tab_ring_and_narrow_fit() {
        use crate::text_flow::check::assert_no_horizontal_overflow;
        use rune::{Key, PaintCommand};

        let mut st = busy_state();
        st.app.user.role = "owner".into();
        let room_id = st.app.active_session.expect("busy_state room");
        st.sandbox_ui.data = Some(sandbox_status_for(room_id, "sb-fit1", "starting"));

        let kit_ring = crate::theme_kit::build_kit_cached_for_state(&st)
            .c
            .border_focus;
        let mut rt = run(st, line_only, (1400.0, 120.0));
        check_line(&rt, "X-238 busy 1400");
        assert_no_horizontal_overflow(&rt, BAR_KEY, "X-238 busy 1400");
        assert!(
            live(&rt)
                .iter()
                .any(|e| e.text.as_deref() == Some("Sandbox · starting")),
            "X-238: wide busy line must show 'Sandbox · starting'"
        );

        // Tab reaches status-sandbox-pill and draws the kit focus ring.
        let mut clock = 3.0;
        let mut reached = false;
        for _ in 0..20 {
            press_key_and_settle(&mut rt, Key::Tab, &mut clock);
            if rt.presented_focus_key() == Some("status-sandbox-pill") {
                reached = true;
                break;
            }
        }
        assert!(reached, "X-238: Tab must reach status-sandbox-pill");
        let snap = rt.frame_snapshot(clock);
        let has_ring = snap.snapshot.commands.iter().any(|cmd| {
            matches!(
                cmd,
                PaintCommand::Outline {
                    width,
                    offset,
                    color,
                    ..
                } if (*width - 2.0).abs() < 0.05
                    && (*offset - 2.0).abs() < 0.05
                    && (color.r - kit_ring.r).abs() < 0.02
                    && (color.g - kit_ring.g).abs() < 0.02
                    && (color.b - kit_ring.b).abs() < 0.02
            )
        });
        assert!(
            has_ring,
            "X-238: focused status-sandbox-pill must draw kit focus ring"
        );
    }

    #[inline(never)]
    fn check_sandbox_narrow_width(room_id: ConversationId, width: f32) -> bool {
        use crate::text_flow::check::assert_no_horizontal_overflow;

        let mut st = busy_state();
        st.app.user.role = "owner".into();
        st.sandbox_ui.data = Some(sandbox_status_for(room_id, "sb-fit1", "running"));
        let rt = run(st, line_only, (width, 120.0));
        let label = format!("X-238 busy {width} pt");
        check_line(&rt, &label);
        assert_no_horizontal_overflow(&rt, BAR_KEY, &label);
        live(&rt).iter().any(|e| e.text.as_deref() == Some("Sandbox"))
    }

    #[test]
    fn t108_x238_sandbox_pill_shows_and_opens_diff() {
        assert_sandbox_pill_opens_diff_and_updates_memo();
        assert_sandbox_pill_hidden_when_unmapped_or_non_owner();
        assert_sandbox_pill_tab_ring_and_narrow_fit();

        let mut saw_short = false;
        for width in [900.0_f32, 640.0, 480.0, 320.0] {
            if check_sandbox_narrow_width(101, width) {
                saw_short = true;
            }
        }
        assert!(
            saw_short,
            "X-238: narrow status line should take short 'Sandbox' form before dropping"
        );
    }

    #[inline(never)]
    fn assert_guard_chip_hidden_when_not_installed() {
        use crate::text_flow::check::assert_no_horizontal_overflow;
        use pp_protocol::types::GuardStatus;

        let mut st = busy_state();
        st.app.guard = GuardStatus {
            enabled: false,
            available: false,
            ready: false,
            ..GuardStatus::default()
        };
        let mut rt = run(st, line_only, (1400.0, 120.0));
        let shown = check_line(&rt, "X-163 guard not installed");
        assert_no_horizontal_overflow(&rt, BAR_KEY, "X-163 guard not installed");
        assert!(
            !shown.contains(&Slot::Guard),
            "X-163: status line must omit Slot::Guard when enabled == false && available == false"
        );
        assert!(
            rect(&rt, "status-guard").is_none(),
            "X-163: status-guard element must not be drawn when guard is not installed"
        );
        assert!(
            !live(&rt)
                .iter()
                .any(|e| e.text.as_deref() == Some("guard off")),
            "X-163: 'guard off' must not appear when guard is not installed"
        );

        // Becoming available (installed, still off) updates memo version and reveals 'guard off'.
        let v_uninstalled =
            crate::ui::memo_versions::status_version(&rt.state, rt.state.app.active_room());
        rt.update(|s, _| s.app.guard.available = true);
        let v_installed_off =
            crate::ui::memo_versions::status_version(&rt.state, rt.state.app.active_room());
        assert_ne!(
            v_installed_off, v_uninstalled,
            "X-163: status_version must change when guard becomes available"
        );
        rt.frame(3.0);
        rt.frame(3.5);
        let shown = check_line(&rt, "X-163 guard installed but off");
        assert_no_horizontal_overflow(&rt, BAR_KEY, "X-163 guard installed but off");
        assert!(
            shown.contains(&Slot::Guard) && rect(&rt, "status-guard").is_some(),
            "X-163: installed-but-off guard (available == true, enabled == false) must still show"
        );
        assert!(
            live(&rt)
                .iter()
                .any(|e| e.text.as_deref() == Some("guard off")),
            "X-163: installed-but-off guard must show 'guard off'"
        );
    }

    #[inline(never)]
    fn assert_failed_guard_still_shows() {
        use crate::text_flow::check::assert_no_horizontal_overflow;
        use pp_protocol::types::GuardStatus;

        let mut st = busy_state();
        st.app.guard = GuardStatus {
            enabled: true,
            available: false,
            ready: false,
            detail: Some("Lancet Guard is on but failed to load".into()),
            ..GuardStatus::default()
        };
        let rt = run(st, line_only, (1400.0, 120.0));
        let shown = check_line(&rt, "X-163 failed guard");
        assert_no_horizontal_overflow(&rt, BAR_KEY, "X-163 failed guard");
        assert!(
            shown.contains(&Slot::Guard),
            "X-163: failed guard (enabled == true && available == false) must keep Slot::Guard"
        );
        assert!(
            rect(&rt, "status-guard").is_some(),
            "X-163: failed guard must still render status-guard pill"
        );
        assert!(
            live(&rt)
                .iter()
                .any(|e| e.text.as_deref() == Some("guard failed")),
            "X-163 / X-311: failed guard pill must display 'guard failed'"
        );
    }

    #[inline(never)]
    fn assert_active_guard_still_shows() {
        use crate::text_flow::check::assert_no_horizontal_overflow;
        use pp_protocol::types::GuardStatus;

        let mut st = busy_state();
        st.app.guard = GuardStatus {
            enabled: true,
            available: true,
            ready: true,
            ..GuardStatus::default()
        };
        let rt = run(st, line_only, (1400.0, 120.0));
        let shown = check_line(&rt, "X-163 active guard");
        assert_no_horizontal_overflow(&rt, BAR_KEY, "X-163 active guard");
        assert!(
            shown.contains(&Slot::Guard) && rect(&rt, "status-guard").is_some(),
            "X-163: active guard must show status-guard pill"
        );
        assert!(
            live(&rt)
                .iter()
                .any(|e| e.text.as_deref() == Some("guard active")),
            "X-163: active guard must show 'guard active'"
        );
    }

    #[test]
    fn t136_x163_no_guard_chip_when_not_installed() {
        assert_guard_chip_hidden_when_not_installed();
    }

    #[test]
    fn t136_x163_failed_guard_still_shows() {
        assert_failed_guard_still_shows();
        assert_active_guard_still_shows();
    }

    fn t140_settings_only(s: &DesktopState, _: &mut Cx<DesktopState>) -> El {
        let k = crate::theme_kit::build_kit_cached_for_state(s);
        crate::ui::sheets_settings::render_settings_workspace(
            s,
            &k,
            crate::ui::overlays::OverlayGeometry {
                window: (960.0, 760.0),
                top_inset: 0.0,
            },
            pp_state::ActiveModal::Settings,
        )
    }

    #[inline(never)]
    fn t140_assert_status_line_failed_guard() {
        use crate::text_flow::check::assert_no_horizontal_overflow;
        use pp_protocol::types::GuardStatus;

        let mut st = busy_state();
        st.app.guard = GuardStatus {
            enabled: true,
            available: false,
            ready: false,
            detail: Some("Lancet Guard is on but failed to load".into()),
            ..GuardStatus::default()
        };
        let rt = run(st, line_only, (1400.0, 120.0));
        let shown = check_line(&rt, "T-140 X-311 failed guard");
        assert_no_horizontal_overflow(&rt, BAR_KEY, "T-140 X-311 failed guard");
        assert!(
            shown.contains(&Slot::Guard) && rect(&rt, "status-guard").is_some(),
            "T-140 X-311: enabled && !available guard must keep status-guard pill"
        );
        assert!(
            live(&rt)
                .iter()
                .any(|e| e.text.as_deref() == Some("guard failed")),
            "T-140 X-311: enabled && !available guard must say 'guard failed' in status line"
        );
        assert!(
            !live(&rt)
                .iter()
                .any(|e| e.text.as_deref() == Some("guard…")),
            "T-140 X-311: enabled && !available guard must not say 'guard…'"
        );
    }

    #[inline(never)]
    fn t140_assert_settings_failed_guard() {
        use crate::text_flow::check::assert_no_horizontal_overflow;
        use pp_protocol::types::GuardStatus;

        let mut st = DesktopState::new_with_demo(None, None, false);
        st.app.user.role = "owner".into();
        st.app.guard = GuardStatus {
            enabled: true,
            available: false,
            ready: false,
            detail: Some("Lancet Guard is on but failed to load".into()),
            ..GuardStatus::default()
        };
        st.open_settings_section(crate::app_state::SettingsSection::Runtime);
        let rt = run(st, t140_settings_only, (960.0, 760.0));
        assert_no_horizontal_overflow(
            &rt,
            "settings-workspace-panel",
            "T-140 X-311 settings failed guard",
        );
        assert!(
            live(&rt)
                .iter()
                .any(|e| e.text.as_deref() == Some("Lancet Guard failed to load")),
            "T-140 X-311: Server Settings must say 'Lancet Guard failed to load' when enabled && !available"
        );
        assert!(
            !live(&rt)
                .iter()
                .any(|e| e.text.as_deref() == Some("Lancet Guard warming up")),
            "T-140 X-311: Server Settings must not say 'Lancet Guard warming up'"
        );
    }

    #[test]
    fn t140_x311_enabled_unavailable_guard_says_failed() {
        t140_assert_status_line_failed_guard();
        t140_assert_settings_failed_guard();
        assert_guard_chip_hidden_when_not_installed();
    }

    #[inline(never)]
    fn a11y16_tab_to(rt: &mut Runtime<DesktopState>, target: &str, clock: &mut f64) -> usize {
        for step in 1..=400 {
            press_key_and_settle(rt, rune::Key::Tab, clock);
            if rt.presented_focus_key() == Some(target) {
                println!("a11y16: Tab reached `{target}` in {step} steps");
                return step;
            }
        }
        panic!(
            "a11y16: Tab did not reach `{target}` within 400 steps; last focus = {:?}",
            rt.presented_focus_key()
        );
    }

    #[inline(never)]
    fn a11y16_check_topbar_at(
        width: f32,
        height: f32,
        expect_wt_text: &str,
        check_keyboard: bool,
    ) {
        use crate::text_flow::check::{assert_no_horizontal_overflow, rect_of};
        use pp_protocol::types::{BranchStatus, SessionWorktree};
        use rune::Key;

        let mut st = DesktopState::new_with_demo(None, None, true);
        st.apply_scene("chat");
        st.app.demo_mode = false;
        st.app.connection = ConnectionStatus::Connected {
            url: format!("http://{HOST}"),
        };
        let room = st.app.rooms.get_mut(&101).expect("demo room 101");
        room.branch = Some(BranchStatus::Branch {
            branch: "feat/a11y-16".into(),
        });
        room.header.worktree = Some(SessionWorktree {
            path: Some("/work/wt/a11y-16".into()),
            branch: "feat/a11y-16".into(),
            source: "/work/repo".into(),
        });
        st.app.active_session = Some(101);

        let mut rt = run(st, crate::ui::render_root, (width, height));
        let label = format!("a11y16 topbar {width}x{height}");
        assert_no_horizontal_overflow(&rt, "topbar-", &label);

        let bar = rect_of(&rt, "topbar-row-101");
        assert!(
            (bar[3] - 52.0).abs() < 0.5,
            "{label}: topbar height must remain 52.0 pt, got {:.1}",
            bar[3]
        );

        let els = live(&rt);
        assert!(
            els.iter().any(|e| e.text.as_deref() == Some(expect_wt_text)),
            "{label}: expected worktree text {expect_wt_text:?}"
        );
        for key in ["topbar-branch-101", "topbar-worktree-101"] {
            let el = els
                .iter()
                .find(|e| e.key.as_deref() == Some(key))
                .unwrap_or_else(|| panic!("{label}: missing `{key}`"));
            assert_eq!(el.role, "button", "{label}: `{key}` must be a button");
            assert!(el.focusable, "{label}: `{key}` must be focusable");
            assert!(
                el.rect[2] >= 24.0 - 0.1 && el.rect[3] >= 24.0 - 0.1,
                "{label}: `{key}` rect {:.1}x{:.1} pt is smaller than 24x24 pt",
                el.rect[2],
                el.rect[3]
            );
            assert!(
                el.target[2] >= 24.0 - 0.1 && el.target[3] >= 24.0 - 0.1,
                "{label}: `{key}` hit target {:.1}x{:.1} pt is smaller than 24x24 pt",
                el.target[2],
                el.target[3]
            );
        }

        let bad: Vec<_> = rt
            .a11y_audit()
            .into_iter()
            .filter(|i| {
                i.key.as_deref().is_some_and(|k| {
                    k.starts_with("topbar-branch-") || k.starts_with("topbar-worktree-")
                })
            })
            .collect();
        assert!(
            bad.is_empty(),
            "{label}: expected zero a11y audit issues on topbar chips, got {bad:#?}"
        );

        if check_keyboard {
            let mut clock = 3.0;
            rt.update(|_, tx| tx.blur());
            clock += 0.25;
            rt.frame(clock);
            a11y16_tab_to(&mut rt, "topbar-branch-101", &mut clock);
            press_key_and_settle(&mut rt, Key::Enter, &mut clock);
            assert_eq!(
                rt.state.app.active_modal,
                Some(ActiveModal::BranchPicker),
                "{label}: Return on topbar-branch-101 must open BranchPicker"
            );
            press_key_and_settle(&mut rt, Key::Escape, &mut clock);
            assert_eq!(rt.state.app.active_modal, None);

            rt.update(|_, tx| tx.blur());
            clock += 0.25;
            rt.frame(clock);
            a11y16_tab_to(&mut rt, "topbar-worktree-101", &mut clock);
            press_key_and_settle(&mut rt, Key::Text(" ".into()), &mut clock);
            assert_eq!(
                rt.state.overlay,
                Some(Overlay::Worktree),
                "{label}: Space on topbar-worktree-101 must open Worktree overlay"
            );
            press_key_and_settle(&mut rt, Key::Escape, &mut clock);
            assert_eq!(rt.state.overlay, None);
        }
    }

    #[inline(never)]
    fn a11y16_check_busy_status_line(width: f32) {
        use crate::text_flow::check::assert_no_horizontal_overflow;

        let rt = run(busy_state(), line_only, (width, 120.0));
        let label = format!("a11y16 status line {width} pt");
        let bar = rect(&rt, BAR_KEY).expect("status-line bar");
        assert!(
            (bar[3] - 28.0).abs() < 0.5,
            "{label}: status line height must remain 28.0 pt, got {:.1}",
            bar[3]
        );
        check_line(&rt, &label);
        assert_no_horizontal_overflow(&rt, BAR_KEY, &label);

        let buttons: Vec<_> = live(&rt)
            .into_iter()
            .filter(|e| {
                e.key.as_deref().is_some_and(|k| k.starts_with("status-")) && e.role == "button"
            })
            .collect();
        assert!(
            !buttons.is_empty(),
            "{label}: expected interactive status-* buttons"
        );
        if width >= 1400.0 {
            for expected in [
                "status-connection-pill",
                "status-context-meter",
                "status-agy-pill",
                "status-ask-someone-pill",
                "status-sandbox-pill",
                "status-people",
                "status-usage-pill",
                "status-spend",
                "status-jobs-pill",
                "status-schedules-pill",
                "status-guard",
                "status-shortcuts",
            ] {
                assert!(
                    buttons.iter().any(|b| b.key.as_deref() == Some(expected)),
                    "{label}: expected `{expected}` to be rendered as a button"
                );
            }
        }
        for btn in &buttons {
            let key = btn.key.as_deref().unwrap_or("");
            assert!(btn.focusable, "{label}: `{key}` must be focusable");
            assert!(
                btn.rect[2] >= 24.0 - 0.1 && btn.rect[3] >= 24.0 - 0.1,
                "{label}: `{key}` rect {:.1}x{:.1} pt is smaller than 24x24 pt",
                btn.rect[2],
                btn.rect[3]
            );
            assert!(
                btn.target[2] >= 24.0 - 0.1 && btn.target[3] >= 24.0 - 0.1,
                "{label}: `{key}` hit target {:.1}x{:.1} pt is smaller than 24x24 pt",
                btn.target[2],
                btn.target[3]
            );
        }

        let bad: Vec<_> = rt
            .a11y_audit()
            .into_iter()
            .filter(|i| i.key.as_deref().is_some_and(|k| k.starts_with("status-")))
            .collect();
        assert!(
            bad.is_empty(),
            "{label}: expected zero a11y audit issues on status-*, got {bad:#?}"
        );
    }

    #[inline(never)]
    fn a11y16_check_tokens_and_offline_status_line() {
        use crate::text_flow::check::assert_no_horizontal_overflow;

        let mut st = busy_state();
        st.app.connection_id = None;
        st.app.connection = ConnectionStatus::Disconnected;
        st.app
            .rooms
            .get_mut(&101)
            .expect("demo room 101")
            .agent
            .context_window = None;

        let rt = run(st, line_only, (1400.0, 120.0));
        let label = "a11y16 tokens+offline 1400 pt";
        let bar = rect(&rt, BAR_KEY).expect("status-line bar");
        assert!(
            (bar[3] - 28.0).abs() < 0.5,
            "{label}: status line height must remain 28.0 pt, got {:.1}",
            bar[3]
        );
        check_line(&rt, label);
        assert_no_horizontal_overflow(&rt, BAR_KEY, label);

        let els = live(&rt);
        for key in [
            "status-connection-pill",
            "status-reconnect-btn",
            "status-context-tokens",
            "status-shortcuts",
        ] {
            let btn = els
                .iter()
                .find(|e| e.key.as_deref() == Some(key))
                .unwrap_or_else(|| panic!("{label}: missing `{key}`"));
            assert_eq!(btn.role, "button", "{label}: `{key}` role");
            assert!(btn.focusable, "{label}: `{key}` focusable");
            assert!(
                btn.rect[2] >= 24.0 - 0.1 && btn.rect[3] >= 24.0 - 0.1,
                "{label}: `{key}` rect {:.1}x{:.1} pt < 24x24 pt",
                btn.rect[2],
                btn.rect[3]
            );
            assert!(
                btn.target[2] >= 24.0 - 0.1 && btn.target[3] >= 24.0 - 0.1,
                "{label}: `{key}` hit target {:.1}x{:.1} pt < 24x24 pt",
                btn.target[2],
                btn.target[3]
            );
        }

        let bad: Vec<_> = rt
            .a11y_audit()
            .into_iter()
            .filter(|i| i.key.as_deref().is_some_and(|k| k.starts_with("status-")))
            .collect();
        assert!(
            bad.is_empty(),
            "{label}: expected zero a11y audit issues on status-*, got {bad:#?}"
        );
    }

    #[inline(never)]
    fn a11y16_check_budget_prefixes() {
        use crate::ui::a11y_budget_tests::{Counts, View, measure_prefixes};

        let prefixes = &["topbar-branch-", "topbar-worktree-", "status-"];
        let views = [
            (View::Home, (1280.0, 800.0)),
            (View::Home, (800.0, 600.0)),
            (View::Session, (1280.0, 800.0)),
            (View::Session, (800.0, 600.0)),
            (View::RunningBoard, (1280.0, 800.0)),
            (View::RunningBoard, (800.0, 600.0)),
            (View::SubagentsBoard, (1280.0, 800.0)),
            (View::SessionIndex, (1280.0, 800.0)),
            (View::TeamBar, (1280.0, 800.0)),
            (View::ComposerBars, (1280.0, 800.0)),
        ];
        for (view, size) in views {
            let counts = measure_prefixes(view, size, prefixes);
            assert_eq!(
                counts,
                Counts::default(),
                "a11y16: {view:?} {}x{} expected 0 issues for A11Y-16 prefixes, got {counts:?}",
                size.0,
                size.1
            );
        }
    }

    #[test]
    fn a11y16_topbar_and_status_targets_24pt() {
        a11y16_check_topbar_at(1280.0, 800.0, "worktree", true);
        a11y16_check_topbar_at(800.0, 600.0, "wt", false);
        a11y16_check_busy_status_line(1400.0);
        a11y16_check_busy_status_line(320.0);
        a11y16_check_tokens_and_offline_status_line();
        a11y16_check_budget_prefixes();
    }

    #[inline(never)]
    fn b3_29d_busy_with_prefs(prefs_json: &str) -> DesktopState {
        let mut st = busy_state();
        let prefs: pp_state::LocalPrefs =
            serde_json::from_str(prefs_json).expect("B3-29d test prefs JSON parses");
        st.hydrate_from_prefs(prefs);
        st
    }

    #[inline(never)]
    fn b3_29d_check_hidden_wide_and_narrow() {
        use crate::text_flow::check::assert_no_horizontal_overflow;

        let prefs = r#"{"statusHidden":["core:cache","core:spend","desktop:help"]}"#;
        let rt = run(b3_29d_busy_with_prefs(prefs), line_only, (1400.0, 120.0));
        let shown = check_line(&rt, "B3-29d hidden 1400 pt");
        assert_no_horizontal_overflow(&rt, BAR_KEY, "B3-29d hidden 1400 pt");

        assert!(
            !shown.contains(&Slot::Cache) && rect(&rt, "status-cache").is_none(),
            "B3-29d: hidden core:cache must not render"
        );
        assert!(
            !shown.contains(&Slot::Spend) && rect(&rt, "status-spend").is_none(),
            "B3-29d: hidden core:spend must not render"
        );
        assert!(
            !shown.contains(&Slot::Help) && rect(&rt, "status-shortcuts").is_none(),
            "B3-29d: hidden desktop:help must not render"
        );
        for kept in [
            Slot::Connection,
            Slot::Context,
            Slot::People,
            Slot::Usage,
            Slot::Jobs,
            Slot::Schedules,
            Slot::Guard,
        ] {
            assert!(
                shown.contains(&kept),
                "B3-29d: non-hidden slot {kept:?} must still render"
            );
        }

        // Narrow bar still drops remaining items in MOVES priority order with zero overflow.
        let rt_narrow = run(b3_29d_busy_with_prefs(prefs), line_only, (480.0, 120.0));
        let narrow_shown = check_line(&rt_narrow, "B3-29d hidden 480 pt");
        assert_no_horizontal_overflow(&rt_narrow, BAR_KEY, "B3-29d hidden 480 pt");
        assert!(narrow_shown.contains(&Slot::Connection));
        assert!(narrow_shown.contains(&Slot::Context));
        assert!(!narrow_shown.contains(&Slot::Cache));
        assert!(!narrow_shown.contains(&Slot::Spend));
        assert!(!narrow_shown.contains(&Slot::Help));
    }

    #[test]
    fn b3_29d_hidden_item_does_not_render() {
        b3_29d_check_hidden_wide_and_narrow();
    }

    #[inline(never)]
    fn b3_29d_check_cluster_order() {
        use crate::text_flow::check::assert_no_horizontal_overflow;

        // Reorder within left cluster (People before Context) and within right cluster
        // (Schedules, Spend, Usage), plus attempt a cross-cluster swap (Spend before Context).
        let prefs = r#"{"statusOrder":["core:spend","core:here","core:context","core:schedules","core:usage"]}"#;
        let rt = run(b3_29d_busy_with_prefs(prefs), line_only, (1400.0, 120.0));
        check_line(&rt, "B3-29d cluster order 1400 pt");
        assert_no_horizontal_overflow(&rt, BAR_KEY, "B3-29d cluster order 1400 pt");

        let left = rect(&rt, "status-left").expect("status-left");
        let right = rect(&rt, "status-right").expect("status-right");
        let conn = rect(&rt, "status-connection-pill").expect("connection pill");
        let people = rect(&rt, "status-people").expect("people pill");
        let ctx = rect(&rt, "status-context-meter").expect("context pill");
        let spend = rect(&rt, "status-spend").expect("spend pill");
        let sched = rect(&rt, "status-schedules-pill").expect("schedules pill");
        let usage = rect(&rt, "status-usage-pill").expect("usage pill");

        // Left cluster: Connection stays first; People moved ahead of Context inside status-left.
        assert!(
            conn[0] < people[0] && people[0] < ctx[0],
            "B3-29d: expected connection ({}) < people ({}) < context ({})",
            conn[0],
            people[0],
            ctx[0]
        );
        assert!(
            people[0] + people[2] <= left[0] + left[2] + 0.5
                && ctx[0] + ctx[2] <= left[0] + left[2] + 0.5,
            "B3-29d: left-cluster items must remain inside status-left"
        );

        // Right cluster: Spend stays in right cluster (no cross-cluster move); Spend < Schedules < Usage.
        assert!(
            spend[0] >= right[0] - 0.5,
            "B3-29d: right-cluster item core:spend ({}) must not cross into status-left (right starts at {})",
            spend[0],
            right[0]
        );
        assert!(
            spend[0] < sched[0] && sched[0] < usage[0],
            "B3-29d: expected spend ({}) < schedules ({}) < usage ({})",
            spend[0],
            sched[0],
            usage[0]
        );
    }

    #[test]
    fn b3_29d_order_applies_inside_cluster() {
        b3_29d_check_cluster_order();
    }

    #[inline(never)]
    fn b3_29d_check_fixed_connection_and_guard() {
        use crate::text_flow::check::assert_no_horizontal_overflow;

        // Try to hide Connection and Guard, and try to move Guard to the front / Connection to the end.
        let prefs = r#"{"statusOrder":["core:guard","desktop:help","core:spend","core:connection"],"statusHidden":["core:connection","core:guard","desktop:reconnect"]}"#;
        let rt = run(b3_29d_busy_with_prefs(prefs), line_only, (1400.0, 120.0));
        let shown = check_line(&rt, "B3-29d fixed slots 1400 pt");
        assert_no_horizontal_overflow(&rt, BAR_KEY, "B3-29d fixed slots 1400 pt");

        assert!(
            shown.first() == Some(&Slot::Connection),
            "B3-29d: Connection cannot hide and must stay first, got {shown:?}"
        );
        assert!(
            shown.last() == Some(&Slot::Guard),
            "B3-29d: Guard cannot hide and must stay last, got {shown:?}"
        );

        let conn = rect(&rt, "status-connection-pill").expect("connection pill must render");
        let ctx = rect(&rt, "status-context-meter").expect("context pill");
        let guard = rect(&rt, "status-guard").expect("guard pill must render");
        let help = rect(&rt, "status-shortcuts").expect("shortcuts button");
        let spend = rect(&rt, "status-spend").expect("spend pill");

        assert!(
            conn[0] < ctx[0],
            "B3-29d: Connection ({}) must remain leftmost before Context ({})",
            conn[0],
            ctx[0]
        );
        assert!(
            guard[0] > help[0] && guard[0] > spend[0],
            "B3-29d: Guard ({}) must remain rightmost after Help ({}) and Spend ({})",
            guard[0],
            help[0],
            spend[0]
        );

        // Offline state: Reconnect stays visible right beside Connection even if listed in statusHidden.
        let mut offline = b3_29d_busy_with_prefs(prefs);
        offline.app.connection_id = None;
        offline.app.connection = ConnectionStatus::Disconnected;
        let rt_off = run(offline, line_only, (1400.0, 120.0));
        let off_shown = check_line(&rt_off, "B3-29d fixed offline 1400 pt");
        assert!(
            off_shown.starts_with(&[Slot::Connection, Slot::Reconnect]),
            "B3-29d: Connection and Reconnect must stay fixed at start when offline, got {off_shown:?}"
        );
    }

    #[test]
    fn b3_29d_connection_cannot_hide_guard_stays_last() {
        b3_29d_check_fixed_connection_and_guard();
    }

    #[test]
    fn subscription_usage_pill_appears_for_refreshable_and_updates_on_snapshot() {
        let now = 1_797_500_000_000u64;
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let mut st = DesktopState::new_with_demo(Some(tx), None, true);
        st.apply_scene("chat");
        st.app.demo_mode = false;
        st.app.user.role = "owner".into();
        st.app.active_session = Some(101);
        st.app.connection = ConnectionStatus::Connected {
            url: format!("http://{HOST}"),
        };
        // Demo room 101 uses anthropic / claude-sonnet-4-6.
        // 1) Refreshable subscription with no-data still shows compact "Usage" button.
        st.app.usage_snapshot = Some(
            from_value(json!({
                "at": now,
                "providers": [
                    {
                        "id": "anthropic",
                        "name": "Anthropic",
                        "kind": "subscription",
                        "status": "no-data",
                        "refreshable": true,
                        "windows": []
                    }
                ]
            }))
            .expect("refreshable no-data"),
        );

        let mut rt = run(st, line_only, (1400.0, 120.0));
        let pill = live(&rt)
            .into_iter()
            .find(|e| e.key.as_deref() == Some("status-usage-pill"))
            .expect("refreshable subscription with no-data must show status-usage-pill");
        assert_eq!(pill.role, "button");
        assert!(
            live(&rt).iter().any(|e| e.text.as_deref() == Some("Usage")),
            "idle refreshable subscription pill must read 'Usage'"
        );
        let bad_a11y: Vec<_> = rt
            .a11y_audit()
            .into_iter()
            .filter(|i| i.key.as_deref() == Some("status-usage-pill"))
            .collect();
        assert!(bad_a11y.is_empty(), "idle usage pill a11y: {bad_a11y:#?}");

        // Clicking the idle pill opens UsageSpend and triggers LoadUsage.
        rt.click("status-usage-pill");
        rt.frame(1.0);
        assert_eq!(rt.state.app.active_modal, Some(ActiveModal::UsageSpend));
        let mut saw_load = false;
        while let Ok(cmd) = rx.try_recv() {
            if matches!(cmd, BackendCommand::App(pp_state::AppAction::LoadUsage)) {
                saw_load = true;
            }
        }
        assert!(saw_load, "clicking status-usage-pill must dispatch LoadUsage");

        // 2) Snapshot updates with model-tiered subscription windows: Sonnet picks 7d_sonnet (90% used), ignores 7d_opus (98% used).
        rt.update(|s, _| {
            s.app.active_modal = None;
            s.apply_backend_event(crate::worker::BackendEvent::Server(
                pp_protocol::types::ServerEvent::UsageSnapshotLoaded(
                    from_value(json!({
                        "at": now + 1000,
                        "providers": [
                            {
                                "id": "anthropic",
                                "name": "Anthropic",
                                "kind": "subscription",
                                "status": "reported",
                                "asOf": now + 1000,
                                "refreshable": true,
                                "windows": [
                                    { "id": "5h", "tag": "5h", "label": "5-hour window", "left": 59, "resetAt": now + 3_600_000, "state": "ok" },
                                    { "id": "7d_sonnet", "tag": "7d", "label": "Weekly window (Sonnet)", "left": 10, "resetAt": now + 86_400_000, "model": "sonnet", "state": "low" },
                                    { "id": "7d_opus", "tag": "7d", "label": "Weekly window (Opus)", "left": 2, "resetAt": now + 86_400_000, "model": "opus", "state": "low" }
                                ]
                            }
                        ]
                    }))
                    .expect("populated snapshot"),
                ),
            ));
        });
        rt.frame(2.0);
        assert!(
            live(&rt)
                .iter()
                .any(|e| e.text.as_deref() == Some("Low 7d 90% used")),
            "status-usage-pill must update to active model's tightest subscription window ('Low 7d 90% used'), got {:?}",
            live(&rt)
                .iter()
                .filter_map(|e| e.text.as_deref())
                .collect::<Vec<_>>()
        );

        // 3) Expired window on refreshable subscription renders 'Reset'.
        rt.update(|s, _| {
            s.app.usage_snapshot = Some(
                from_value(json!({
                    "at": now + 2000,
                    "providers": [
                        {
                            "id": "anthropic",
                            "name": "Anthropic",
                            "kind": "subscription",
                            "status": "reported",
                            "refreshable": true,
                            "windows": [
                                { "id": "5h", "tag": "5h", "label": "5-hour window", "left": 50, "resetAt": now + 1000, "state": "ok" }
                            ]
                        }
                    ]
                }))
                .expect("reset snapshot"),
            );
        });
        rt.frame(3.0);
        assert!(
            live(&rt).iter().any(|e| e.text.as_deref() == Some("Reset")),
            "expired refreshable subscription must show 'Reset'"
        );

        // 4) Non-refreshable provider with no-data hides the status-usage-pill.
        rt.update(|s, _| {
            s.app.usage_snapshot = Some(
                from_value(json!({
                    "at": now + 3000,
                    "providers": [
                        {
                            "id": "anthropic",
                            "name": "Anthropic",
                            "kind": "key",
                            "status": "no-data",
                            "windows": []
                        }
                    ]
                }))
                .expect("non-refreshable no-data"),
            );
        });
        rt.frame(4.0);
        assert!(
            !live(&rt)
                .iter()
                .any(|e| e.key.as_deref() == Some("status-usage-pill")),
            "non-refreshable no-data provider must not show status-usage-pill"
        );
    }

    #[test]
    fn detail_only_usage_pill_renders_deepseek_ok_limited_and_percent_window() {
        let now = 1_797_500_000_000u64;
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        let mut st = DesktopState::new_with_demo(Some(tx), None, true);
        st.apply_scene("chat");
        st.app.demo_mode = false;
        st.app.user.role = "owner".into();
        st.app.active_session = Some(101);
        st.app.connection = ConnectionStatus::Connected {
            url: format!("http://{HOST}"),
        };
        st.app.rooms.entry(101).or_default().agent.model = Some(pp_protocol::types::ModelRef {
            provider: "deepseek".into(),
            model_id: "deepseek-chat".into(),
        });

        // 1) DeepSeek ok prepaid balance (detail-only, no percent/tag).
        st.app.usage_snapshot = Some(
            from_value(json!({
                "at": now,
                "providers": [
                    {
                        "id": "deepseek",
                        "name": "DeepSeek",
                        "kind": "key",
                        "status": "reported",
                        "asOf": now,
                        "refreshable": true,
                        "windows": [
                            {
                                "id": "balance",
                                "tag": "",
                                "label": "Prepaid balance",
                                "detail": "$9.25 left · available",
                                "state": "ok"
                            }
                        ]
                    },
                    {
                        "id": "xai",
                        "name": "xAI",
                        "kind": "subscription",
                        "status": "reported",
                        "asOf": now,
                        "refreshable": true,
                        "windows": [
                            {
                                "id": "7d",
                                "tag": "7d",
                                "label": "Weekly window",
                                "left": 82,
                                "detail": "SuperGrok",
                                "resetAt": now + 5 * 86_400_000,
                                "state": "ok"
                            }
                        ]
                    }
                ]
            }))
            .expect("deepseek ok snapshot"),
        );

        let mut rt = run(st, line_only, (1400.0, 120.0));
        let pill = live(&rt)
            .into_iter()
            .find(|e| e.key.as_deref() == Some("status-usage-pill"))
            .expect("DeepSeek detail-only balance must render status-usage-pill");
        assert_eq!(pill.role, "button");
        assert_eq!(
            pill.accessible_name.as_deref(),
            Some("$9.25 left: DeepSeek usage: prepaid balance, $9.25 left · available.")
        );
        assert!(
            live(&rt)
                .iter()
                .any(|e| e.text.as_deref() == Some("$9.25 left")),
            "DeepSeek ok status pill must display '$9.25 left', got {:?}",
            live(&rt)
                .iter()
                .filter_map(|e| e.text.as_deref())
                .collect::<Vec<_>>()
        );
        let bad_a11y: Vec<_> = rt
            .a11y_audit()
            .into_iter()
            .filter(|i| i.key.as_deref() == Some("status-usage-pill"))
            .collect();
        assert!(bad_a11y.is_empty(), "DeepSeek ok pill a11y: {bad_a11y:#?}");

        // 2) DeepSeek limited prepaid balance.
        rt.update(|s, _| {
            s.app.usage_snapshot = Some(
                from_value(json!({
                    "at": now + 1_000,
                    "providers": [
                        {
                            "id": "deepseek",
                            "name": "DeepSeek",
                            "kind": "key",
                            "status": "reported",
                            "asOf": now + 1_000,
                            "refreshable": true,
                            "windows": [
                                {
                                    "id": "balance",
                                    "tag": "",
                                    "label": "Prepaid balance",
                                    "detail": "$0.00 left · not enough for calls",
                                    "state": "limited"
                                }
                            ]
                        },
                        {
                            "id": "xai",
                            "name": "xAI",
                            "kind": "subscription",
                            "status": "reported",
                            "asOf": now + 1_000,
                            "refreshable": true,
                            "windows": [
                                {
                                    "id": "7d",
                                    "tag": "7d",
                                    "label": "Weekly window",
                                    "left": 82,
                                    "detail": "SuperGrok",
                                    "resetAt": now + 5 * 86_400_000,
                                    "state": "ok"
                                }
                            ]
                        }
                    ]
                }))
                .expect("deepseek limited snapshot"),
            );
        });
        rt.frame(2.0);
        let limited_pill = live(&rt)
            .into_iter()
            .find(|e| e.key.as_deref() == Some("status-usage-pill"))
            .expect("DeepSeek limited balance must render status-usage-pill");
        assert_eq!(
            limited_pill.accessible_name.as_deref(),
            Some("Limited: DeepSeek usage: limit reached.")
        );
        assert!(
            live(&rt)
                .iter()
                .any(|e| e.text.as_deref() == Some("Limited")),
            "DeepSeek limited status pill must display 'Limited'"
        );

        // 3) Switching to a provider with a normal percent window still shows tag + percent.
        rt.update(|s, _| {
            s.app.rooms.entry(101).or_default().agent.model = Some(pp_protocol::types::ModelRef {
                provider: "xai".into(),
                model_id: "grok-4".into(),
            });
        });
        rt.frame(3.0);
        assert!(
            live(&rt)
                .iter()
                .any(|e| e.text.as_deref() == Some("7d 18% used")),
            "normal percent window must still render '7d 18% used'"
        );
    }
}
