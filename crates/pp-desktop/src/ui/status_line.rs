use std::rc::Rc;

use pp_protocol::types::{
    AgyRunSummary, AskSomeoneQuestion, ConversationId, GuardDisplayState, UsageSnapshot,
};
use pp_state::{ActiveModal, ConnectionStatus, InspectorTab, RoomState};
use rune::{Color, Cursor, El, Icon, TextStyle, col, el, row, spacer, text};
use rune_kit::Kit;

use crate::app_state::{AgyRunViewerState, DesktopState, Overlay};
use crate::theme_kit::PocketTokens;
use crate::ui::icons;
use crate::worker::BackendCommand;

/// Renders the single-line status footer: connection, context window, Antigravity runs,
/// Ask-Someone, people here, reply speed, cache, provider usage, session spend, background
/// jobs, schedules, guard, and shortcuts.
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
        .h(28.0)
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
    for step in MOVES {
        if line_width(&items, form) <= avail {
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

/// The items of the line, in their order on it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Slot {
    Connection,
    Reconnect,
    Context,
    Agy,
    Ask,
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

impl Slot {
    fn is_left(self) -> bool {
        matches!(
            self,
            Self::Connection
                | Self::Reconnect
                | Self::Context
                | Self::Agy
                | Self::Ask
                | Self::People
        )
    }

    fn bit(self) -> u16 {
        1 << self as u16
    }
}

/// A shorter form of one or more items.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Short {
    /// Smaller gaps; jobs and schedules show only their count next to the icon.
    Words,
    /// People: the count, without "here".
    Here,
    /// Provider usage: the percentage, without the window tag.
    Window,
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
    Move::Short(Short::Window),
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
    Dot(f32, Color),
    Icon(&'static Icon, f32, Color),
    Meter { w: f32, frac: f32, fill: Color },
}

impl Part {
    fn width(&self) -> f32 {
        match self {
            Part::Text(s, style, _) => text_width(s, *style),
            Part::Dot(size, _) | Part::Icon(_, size, _) => *size,
            Part::Meter { w, .. } => *w,
        }
    }

    fn into_el(self, t: &PocketTokens) -> El {
        match self {
            Part::Text(s, style, color) => text(s).font(style).color(color),
            Part::Dot(size, color) => el().size(size, size).radius(size / 2.0).fill(color),
            Part::Icon(glyph, size, color) => icons::svg(glyph, size, color),
            Part::Meter { w, frac, fill } => col()
                .w(w)
                .h(3.5)
                .radius(1.75)
                .fill(t.hair_strong)
                .clip_rounded(1.75)
                .child(el().w_frac(frac).h_full().fill(fill)),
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
        self.px * 2.0 + parts + gaps
    }

    fn into_el(self, k: &Kit) -> El {
        let t = self.tokens;
        let mut out = row()
            .key(self.key)
            .items_center()
            .radius(self.radius)
            .fill(self.fill);
        out = match self.square {
            Some(side) => out.center().size(side, side),
            None => out
                .h(if self.keyboard_button { 24.0 } else { 20.0 })
                .gap(self.gap)
                .px(self.px),
        };
        if let Some(border) = self.border {
            out = out.border(BORDER_W, border);
        }
        if let Some(action) = self.action {
            let press = action.press;
            if self.keyboard_button {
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
            out = out
                .role("button")
                .label(action.label)
                .help(action.help)
                .cursor(Cursor::Pointer)
                .hit()
                .hover_fill(self.hover)
                .on_press(move |s: &mut DesktopState| press(s));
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

fn build_items(
    s: &DesktopState,
    room: Option<&RoomState>,
    k: &Kit,
    t: &PocketTokens,
    form: Form,
) -> Vec<(Slot, Pill)> {
    let mut out: Vec<(Slot, Pill)> = Vec::new();
    let mut add = |slot: Slot, item: Option<Pill>| {
        if form.shows(slot)
            && let Some(item) = item
        {
            out.push((slot, item));
        }
    };

    add(Slot::Connection, Some(connection_pill(s, k, t, form)));
    add(Slot::Reconnect, reconnect_pill(s, k, t));
    if let Some(r) = room {
        add(Slot::Context, context_pill(r, k, t, form));
        add(Slot::Agy, agy_pill(r.header.id, &r.agy_runs, k, t));
        add(
            Slot::Ask,
            ask_someone_pill(r.header.id, &r.ask_someone_questions, k, t),
        );
        add(Slot::People, people_pill(r, k, t, form));
        add(
            Slot::Perf,
            format_perf_readout(r.stats.ttft_ms, r.stats.tokens_per_sec).map(|perf| {
                Pill::new("status-perf", t).part(Part::Text(perf, k.ty.small.mono(), t.muted))
            }),
        );
        add(Slot::Cache, cache_readout(r, k, t));
    }
    if let Some(snap) = &s.app.usage_snapshot {
        add(Slot::Usage, usage_tightest_pill(snap, k, t, form));
    }
    if let Some(r) = room {
        add(Slot::Spend, spend_pill(s, r, k, t));
        add(Slot::Jobs, background_jobs_pill(s, r, k, t, form));
        add(Slot::Schedules, schedules_pill(r, k, t, form));
    }
    add(Slot::Guard, Some(guard_pill(s, k, t, form)));
    add(Slot::Help, Some(shortcuts_button(t)));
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
        return Some(pill.part(Part::Text(
            format!("{:.0}%", clamped.round()),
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
    Some(Pill::new("status-cache", t).part(Part::Text(
        format!("cache {:.0}%", pct.clamp(0.0, 100.0).round()),
        k.ty.small.mono(),
        t.muted,
    )))
}

fn usage_tightest_pill(
    snap: &UsageSnapshot,
    k: &Kit,
    t: &PocketTokens,
    form: Form,
) -> Option<Pill> {
    let mut best: Option<(u32, String, String, String)> = None;

    for prov in &snap.providers {
        for win in &prov.windows {
            let Some(left) = win.left else {
                continue;
            };
            let used_pct = 100u32.saturating_sub(left.min(100));
            let replace = match &best {
                None => true,
                Some((best_used, _, _, _)) => used_pct > *best_used,
            };
            if replace {
                let short_tag = if !win.tag.trim().is_empty() {
                    win.tag.trim().to_string()
                } else if !win.label.trim().is_empty() {
                    win.label.trim().to_string()
                } else {
                    prov.name.trim().to_string()
                };
                best = Some((used_pct, short_tag, prov.name.clone(), win.state.clone()));
            }
        }
    }

    let (used_pct, short_tag, prov_name, win_state) = best?;
    let st_lower = win_state.trim().to_ascii_lowercase();
    let is_red = used_pct >= 95
        || matches!(
            st_lower.as_str(),
            "err" | "error" | "exhausted" | "critical" | "red" | "limited"
        );
    let is_amber = !is_red
        && (used_pct >= 75 || matches!(st_lower.as_str(), "warn" | "warning" | "low" | "yellow"));

    let (fg, bg, border) = if is_red {
        (t.err, t.err_soft, Some(t.err.alpha(0.38)))
    } else if is_amber {
        (t.warn, t.warn_soft, Some(t.warn.alpha(0.35)))
    } else {
        (t.muted, Color::TRANSPARENT, None)
    };

    let label = format!("{short_tag} {used_pct}%");
    let shown = if form.short(Short::Window) {
        format!("{used_pct}%")
    } else {
        label.clone()
    };
    let style = if is_red || is_amber {
        k.ty.small_medium.mono()
    } else {
        k.ty.small.mono()
    };
    Some(
        Pill::new("status-usage-pill", t)
            .button(
                format!("{shown}: provider usage ({prov_name}, {label})"),
                "Inspect provider rate-limit windows & spend",
                |s: &mut DesktopState| s.run_named_action("usage-spend"),
            )
            .px(6.0)
            .radius(t.r_pill)
            .fill(bg)
            .hover(k.c.hover)
            .border(border)
            .part(Part::Text(shown, style, fg)),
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

    let (spend_text, color) = match budget {
        Some(b) if b > 0.0 => {
            let col = if spent >= b {
                t.err
            } else if spent >= b * 0.8 {
                t.warn
            } else {
                t.text
            };
            (format!("{}/{}", format_usd(spent), format_usd(b)), col)
        }
        _ => (format_usd(spent), t.text),
    };

    Some(
        Pill::new("status-spend", t)
            .button(
                format!("{spend_text}: session spend"),
                "View session spend, budgets & provider usage",
                |s: &mut DesktopState| s.run_named_action("usage-spend"),
            )
            .px(6.0)
            .hover(k.c.hover)
            .part(Part::Text(spend_text, k.ty.small_medium.mono(), color)),
    )
}

fn background_jobs_pill(
    s: &DesktopState,
    room: &RoomState,
    k: &Kit,
    t: &PocketTokens,
    form: Form,
) -> Option<Pill> {
    let running_in_room = room
        .background
        .iter()
        .filter(|b| b.status.eq_ignore_ascii_case("running") || b.queued)
        .count();

    let header_jobs = s
        .app
        .active_session_item()
        .map(|item| {
            item.background.unwrap_or(0) as usize + item.background_queued.unwrap_or(0) as usize
        })
        .unwrap_or(0);

    let running_count = if room.background.is_empty() {
        header_jobs
    } else {
        running_in_room
    };

    let display_count = if running_count > 0 {
        running_count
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
            .px(8.0)
            .gap(5.0)
            .radius(t.r_pill)
            .fill(t.card)
            .hover(k.c.hover)
            .border(Some(t.hair_strong))
            .part(Part::Icon(
                &icons::TERMINAL,
                11.5,
                if running_count > 0 { t.ok } else { t.muted },
            ))
            .part(Part::Text(
                shown,
                k.ty.small_medium.mono(),
                if running_count > 0 { t.body } else { t.muted },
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

fn guard_pill(s: &DesktopState, k: &Kit, t: &PocketTokens, form: Form) -> Pill {
    let (label, fg, bg, border) = match s.app.guard.display_state() {
        GuardDisplayState::Active => ("guard active", t.ok, t.ok_soft, t.ok.alpha(0.35)),
        GuardDisplayState::WarmingUp => ("guard…", t.warn, t.warn_soft, t.warn.alpha(0.35)),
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
        .px(8.0)
        .gap(5.0)
        .radius(t.r_pill)
        .fill(bg)
        .hover(if s.app.guard.enabled {
            t.ok.alpha(0.20)
        } else {
            t.warn.alpha(0.16)
        })
        .border(Some(border))
        .part(Part::Icon(&icons::SHIELD, 12.0, fg));
    if !form.short(Short::Guard) {
        pill = pill.part(Part::Text(label.into(), k.ty.small_medium, fg));
    }
    pill
}

fn shortcuts_button(t: &PocketTokens) -> Pill {
    let mut pill = Pill::new("status-shortcuts", t)
        .button(
            "Keyboard shortcuts",
            format!("Show keyboard shortcuts ({})", icons::mod_chord("/")),
            |s: &mut DesktopState| s.open_overlay(Overlay::Shortcuts),
        )
        .radius(11.0)
        .part(Part::Icon(&icons::HELP, 13.0, t.muted));
    pill.square = Some(22.0);
    pill
}

// ---------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------

fn is_agy_run_active(run: &AgyRunSummary) -> bool {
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

fn format_perf_readout(ttft_ms: Option<u64>, tps: Option<f64>) -> Option<String> {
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
        (Some(a), Some(b)) => Some(format!("{a} · {b}")),
        (Some(a), None) => Some(a),
        (None, Some(b)) => Some(b),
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
                    Part::Text(s, ..) => Some(s.as_str()),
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
            "5h 42%",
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
}
