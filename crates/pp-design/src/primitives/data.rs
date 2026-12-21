//! Data visualization and structured display primitives: [`Table`], [`MetricTile`],
//! [`ProgressBar`], and [`DiffFrame`].

use std::rc::Rc;

use rune::{Color, Cursor, El, col, el, row, text};
use rune_kit::headless;

use crate::a11y::{MIN_HIT_TARGET, ensure_hit_target_size, focus_ring_inset};
use crate::icons::IconId;
use crate::layout::TextFlow;
use crate::tokens::composite_over;

use super::Ds;
use super::surface::{Badge, BadgeTone};

// ---------------------------------------------------------------------------
// 22. Table
// ---------------------------------------------------------------------------

/// Horizontal alignment of a [`TableColumn`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum TableAlign {
    #[default]
    Left,
    Center,
    Right,
}

/// Column descriptor for [`Table`].
#[derive(Clone, Debug, PartialEq)]
pub struct TableColumn {
    pub id: String,
    pub header: String,
    pub align: TableAlign,
    /// Fixed width in logical points; `None` shares remaining row width via `grow(1.0)`.
    pub width: Option<f32>,
    /// Minimum column width in logical points (default `88.0`).
    pub min_width: f32,
    /// Render cells in monospace tabular figures (`ty.metadata`).
    pub mono: bool,
    /// Optional ARIA sort state (`Some(true)` ascending, `Some(false)` descending).
    pub sort: Option<bool>,
}

impl TableColumn {
    pub fn new(id: impl Into<String>, header: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            header: header.into(),
            align: TableAlign::Left,
            width: None,
            min_width: 88.0,
            mono: false,
            sort: None,
        }
    }

    pub fn align(mut self, align: TableAlign) -> Self {
        self.align = align;
        self
    }

    pub fn width(mut self, width: f32) -> Self {
        self.width = Some(width.max(32.0));
        self
    }

    pub fn min_width(mut self, min_w: f32) -> Self {
        self.min_width = min_w.max(32.0);
        self
    }

    pub fn mono(mut self, mono: bool) -> Self {
        self.mono = mono;
        self
    }

    pub fn sort(mut self, ascending: Option<bool>) -> Self {
        self.sort = ascending;
        self
    }
}

/// One data row inside [`Table`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TableRow {
    pub id: String,
    pub cells: Vec<String>,
    pub selected: bool,
}

impl TableRow {
    pub fn new<I, T>(id: impl Into<String>, cells: I) -> Self
    where
        I: IntoIterator<Item = T>,
        T: Into<String>,
    {
        Self {
            id: id.into(),
            cells: cells.into_iter().map(Into::into).collect(),
            selected: false,
        }
    }

    pub fn selected(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }
}

/// 22. State-free structured data table (`web/style.css:3121-3172`).
///
/// Emits native WAI-ARIA `table` / `row` / `columnheader` / `cell` semantics with exact
/// `row_count`, `column_count`, `row_index`, and `column_index`, horizontal overflow scrolling,
/// hairline cell dividers, and optional interactive row selection (`>= 24pt` target floor).
pub struct Table {
    key: String,
    caption: String,
    columns: Vec<TableColumn>,
    rows: Vec<TableRow>,
    sticky_header: bool,
    scrollable_x: bool,
    empty_label: String,
}

impl Table {
    pub fn new(
        key: impl Into<String>,
        caption: impl Into<String>,
        columns: Vec<TableColumn>,
        rows: Vec<TableRow>,
    ) -> Self {
        Self {
            key: key.into(),
            caption: caption.into(),
            columns,
            rows,
            sticky_header: true,
            scrollable_x: true,
            empty_label: "No rows".into(),
        }
    }

    pub fn sticky_header(mut self, sticky: bool) -> Self {
        self.sticky_header = sticky;
        self
    }

    pub fn scrollable_x(mut self, scroll: bool) -> Self {
        self.scrollable_x = scroll;
        self
    }

    pub fn empty_label(mut self, empty: impl Into<String>) -> Self {
        self.empty_label = empty.into();
        self
    }

    /// Builds a static (non-interactive) data table.
    pub fn build(self, ds: Ds<'_>) -> El {
        self.build_inner::<()>(ds, None)
    }

    /// Builds a data table whose rows are keyboard- and pointer-selectable (`>= 24pt` targets).
    pub fn build_selectable<S: 'static>(
        self,
        ds: Ds<'_>,
        on_select: impl Fn(&mut S, usize) + 'static,
    ) -> El {
        self.build_inner(ds, Some(Rc::new(on_select)))
    }

    fn build_inner<S: 'static>(
        self,
        ds: Ds<'_>,
        on_select: Option<Rc<dyn Fn(&mut S, usize)>>,
    ) -> El {
        let t = ds.tokens;
        let hair = composite_over(t.border.hair, t.surface.pane);
        let col_count = self.columns.len();
        let total_rows = self.rows.len() + 1;
        let cell_px = t.space.sx(12.0).max(8.0);
        let cell_py = t.space.sy(7.0).max(4.0);

        let align_box = |mut cell: El, col_spec: &TableColumn| -> El {
            cell = match col_spec.align {
                TableAlign::Left => cell.justify_start(),
                TableAlign::Center => cell.justify_center(),
                TableAlign::Right => cell.justify_end(),
            };
            if let Some(w) = col_spec.width {
                cell.w(w).min_w(w)
            } else {
                cell.grow(1.0).min_w(col_spec.min_width)
            }
        };

        let mut header_row = row()
            .key(format!("{}-header", self.key))
            .role("row")
            .row_index(1)
            .w_full()
            .min_w(0.0)
            .fill(t.surface.card);

        for (c_idx, col_spec) in self.columns.iter().enumerate() {
            let mut hdr_cell = align_box(
                row()
                    .role("columnheader")
                    .column_index(c_idx + 1)
                    .sorted(col_spec.sort)
                    .items_center()
                    .px(cell_px)
                    .py(cell_py)
                    .child(
                        text(col_spec.header.clone())
                            .font(ds.ty.small_medium)
                            .color(t.ink.text)
                            .truncate(),
                    ),
                col_spec,
            );
            if c_idx + 1 < col_count {
                hdr_cell = hdr_cell.border_sides([0.0, 1.0, 0.0, 0.0], hair);
            }
            header_row = header_row.child(hdr_cell);
        }
        if self.sticky_header {
            header_row = header_row.sticky_top(0.0);
        }

        let mut table_col = col()
            .key(format!("{}-table", self.key))
            .role("table")
            .label(self.caption)
            .row_count(total_rows)
            .column_count(col_count)
            .w_full()
            .min_w(0.0)
            .child(header_row);

        if self.rows.is_empty() {
            table_col = table_col.child(
                row()
                    .w_full()
                    .px(cell_px)
                    .py(t.space.sy(14.0).max(8.0))
                    .justify_center()
                    .border_sides([1.0, 0.0, 0.0, 0.0], hair)
                    .child(text(self.empty_label).font(ds.ty.small).color(t.ink.muted)),
            );
        } else {
            for (r_idx, row_data) in self.rows.into_iter().enumerate() {
                let row_fill = if row_data.selected {
                    t.surface.row_on
                } else {
                    Color::TRANSPARENT
                };
                let mut row_el = row()
                    .key(format!("{}-row-{}", self.key, row_data.id))
                    .role("row")
                    .row_index(r_idx + 2)
                    .w_full()
                    .min_w(0.0)
                    .items_center()
                    .fill(row_fill)
                    .border_sides([1.0, 0.0, 0.0, 0.0], hair);

                for (c_idx, col_spec) in self.columns.iter().enumerate() {
                    let value = row_data.cells.get(c_idx).cloned().unwrap_or_default();
                    let font = if col_spec.mono {
                        ds.ty.metadata
                    } else {
                        ds.ty.ui
                    };
                    let ink = if row_data.selected {
                        t.ink.text
                    } else {
                        t.ink.body
                    };
                    let mut cell = align_box(
                        row()
                            .role("cell")
                            .column_index(c_idx + 1)
                            .items_center()
                            .px(cell_px)
                            .py(cell_py)
                            .child(text(value).font(font).color(ink).truncate()),
                        col_spec,
                    );
                    if c_idx + 1 < col_count {
                        cell = cell.border_sides([0.0, 1.0, 0.0, 0.0], hair);
                    }
                    row_el = row_el.child(cell);
                }

                let row_el = ensure_hit_target_size(row_el, MIN_HIT_TARGET, MIN_HIT_TARGET);
                let built_row = if let Some(ref cb) = on_select {
                    let cb = Rc::clone(cb);
                    let row_label = row_data.cells.join(", ");
                    let interactive = focus_ring_inset(
                        row_el
                            .hover_fill(if row_data.selected {
                                t.surface.row_on
                            } else {
                                t.surface.hover
                            })
                            .press_fill(t.surface.pressed)
                            .motion(t.motion.control_spring())
                            .cursor(Cursor::Pointer)
                            .hit(),
                        t,
                    );
                    let mut btn = headless::Button::new(interactive)
                        .label(row_label)
                        .press_on_return(true)
                        .on_press(move |s: &mut S| cb(s, r_idx))
                        .build()
                        .role("row")
                        .row_index(r_idx + 2);
                    if row_data.selected {
                        btn = btn.checked(true);
                    }
                    btn
                } else {
                    row_el
                };

                table_col = table_col.child(built_row);
            }
        }

        let frame = col()
            .key(self.key)
            .w_full()
            .min_w(0.0)
            .radius(t.radius.card)
            .fill(t.surface.pane)
            .border(1.0, hair)
            .clip_rounded(t.radius.card);

        if self.scrollable_x {
            frame.child(col().w_full().min_w(0.0).scroll_x().child(table_col))
        } else {
            frame.child(table_col)
        }
    }
}

// ---------------------------------------------------------------------------
// 23. MetricTile
// ---------------------------------------------------------------------------

/// Semantic accent tone for [`MetricTile`] values and deltas.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum MetricTone {
    #[default]
    Neutral,
    Accent,
    Ok,
    Warn,
    Err,
}

impl MetricTone {
    fn to_badge_tone(self) -> BadgeTone {
        match self {
            Self::Neutral => BadgeTone::Neutral,
            Self::Accent => BadgeTone::Accent,
            Self::Ok => BadgeTone::Ok,
            Self::Warn => BadgeTone::Warn,
            Self::Err => BadgeTone::Err,
        }
    }
}

/// 23. State-free KPI / telemetry / spend tile (`surface.card`, `radius.card`, `elevation.flat`).
pub struct MetricTile {
    key: Option<String>,
    label: String,
    value: String,
    delta: Option<(String, MetricTone)>,
    caption: Option<String>,
    icon: Option<IconId>,
    tone: MetricTone,
}

impl MetricTile {
    pub fn new(label: impl Into<String>, value: impl Into<String>) -> Self {
        Self {
            key: None,
            label: label.into(),
            value: value.into(),
            delta: None,
            caption: None,
            icon: None,
            tone: MetricTone::Neutral,
        }
    }

    pub fn key(mut self, key: impl Into<String>) -> Self {
        self.key = Some(key.into());
        self
    }

    pub fn delta(mut self, delta: impl Into<String>, tone: MetricTone) -> Self {
        self.delta = Some((delta.into(), tone));
        self
    }

    pub fn caption(mut self, caption: impl Into<String>) -> Self {
        self.caption = Some(caption.into());
        self
    }

    pub fn icon(mut self, icon: IconId) -> Self {
        self.icon = Some(icon);
        self
    }

    pub fn tone(mut self, tone: MetricTone) -> Self {
        self.tone = tone;
        self
    }

    pub fn build(self, ds: Ds<'_>) -> El {
        let t = ds.tokens;
        let value_ink = match self.tone {
            MetricTone::Neutral => t.ink.text,
            MetricTone::Accent => t.accent.accent,
            MetricTone::Ok => t.status.ok,
            MetricTone::Warn => t.status.warn,
            MetricTone::Err => t.status.err,
        };

        let mut a11y = format!("{}: {}", self.label, self.value);
        if let Some((ref d, _)) = self.delta {
            a11y.push_str(", ");
            a11y.push_str(d);
        }
        if let Some(ref c) = self.caption {
            a11y.push_str(", ");
            a11y.push_str(c);
        }

        let mut head = row()
            .w_full()
            .min_w(0.0)
            .items_center()
            .justify_between()
            .gap(6.0)
            .child(
                text(self.label)
                    .font(ds.ty.small_medium)
                    .color(t.ink.muted)
                    .truncate(),
            );
        if let Some(icon) = self.icon {
            head = head.child(icon.render(14.0, t.ink.glyph));
        }

        let mut value_row = row()
            .w_full()
            .min_w(0.0)
            .items_center()
            .gap(t.space.sx(8.0).max(6.0))
            .child(
                text(self.value)
                    .font(ds.ty.title)
                    .color(value_ink)
                    .truncate(),
            );
        if let Some((delta_text, delta_tone)) = self.delta {
            value_row = value_row.child(
                Badge::new(delta_text)
                    .tone(delta_tone.to_badge_tone())
                    .build(ds),
            );
        }

        let mut tile = col()
            .role("group")
            .label(a11y)
            .w_full()
            .min_w(0.0)
            .px(t.space.sx(14.0).max(10.0))
            .py(t.space.sy(12.0).max(8.0))
            .gap(t.space.sy(6.0).max(4.0))
            .radius(t.radius.card)
            .fill(t.surface.card)
            .child(head)
            .child(value_row);

        if let Some(cap) = self.caption {
            tile = tile.child(text(cap).font(ds.ty.small).color(t.ink.muted).flow());
        }
        if let Some(k) = self.key {
            tile = tile.key(k);
        }
        t.elevation.flat.apply(tile)
    }
}

// ---------------------------------------------------------------------------
// 24. ProgressBar
// ---------------------------------------------------------------------------

/// Semantic color tone for [`ProgressBar`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ProgressTone {
    #[default]
    Accent,
    Ok,
    Warn,
    Err,
}

/// 24. State-free determinate or indeterminate progress meter (`web/style.css:552-570`,
/// `role="progressbar"`, `range_value`).
pub struct ProgressBar {
    key: Option<String>,
    label: String,
    /// Progress fraction `0.0..=1.0`, or `None` for indeterminate progress.
    value: Option<f32>,
    tone: ProgressTone,
    height: f32,
    show_header: bool,
    detail: Option<String>,
}

impl ProgressBar {
    /// Creates a determinate progress bar (`value` is clamped to `0.0..=1.0`).
    pub fn determinate(label: impl Into<String>, value: f32) -> Self {
        let clamped = if value.is_finite() {
            value.clamp(0.0, 1.0)
        } else {
            0.0
        };
        Self {
            key: None,
            label: label.into(),
            value: Some(clamped),
            tone: ProgressTone::Accent,
            height: 6.0,
            show_header: false,
            detail: None,
        }
    }

    /// Creates an indeterminate progress bar (`aria-busy="true"`).
    pub fn indeterminate(label: impl Into<String>) -> Self {
        Self {
            key: None,
            label: label.into(),
            value: None,
            tone: ProgressTone::Accent,
            height: 6.0,
            show_header: false,
            detail: None,
        }
    }

    pub fn key(mut self, key: impl Into<String>) -> Self {
        self.key = Some(key.into());
        self
    }

    pub fn tone(mut self, tone: ProgressTone) -> Self {
        self.tone = tone;
        self
    }

    pub fn height(mut self, pt: f32) -> Self {
        self.height = pt.clamp(3.0, 14.0);
        self
    }

    pub fn show_header(mut self, show: bool) -> Self {
        self.show_header = show;
        self
    }

    pub fn detail(mut self, detail: impl Into<String>) -> Self {
        self.detail = Some(detail.into());
        self
    }

    pub fn build(self, ds: Ds<'_>) -> El {
        let t = ds.tokens;
        let fill_color = match self.tone {
            ProgressTone::Accent => t.accent.fill,
            ProgressTone::Ok => t.status.ok,
            ProgressTone::Warn => t.status.warn,
            ProgressTone::Err => t.status.err,
        };
        let track_color = composite_over(t.border.hair_2, t.surface.pane);
        let radius = if self.height <= 4.5 {
            (t.radius.mark - 1.0).max(1.0)
        } else {
            t.radius.pill
        };

        let bar_fill = match self.value {
            Some(frac) => {
                let mut bar = el().h_full().w_frac(frac).radius(radius).fill(fill_color);
                if !t.motion.is_reduced() {
                    bar = bar.motion(t.motion.control_spring());
                }
                bar
            }
            None => el()
                .h_full()
                .w_frac(0.38)
                .radius(radius)
                .fill(fill_color.alpha(0.85)),
        };

        let mut track = row()
            .role("progressbar")
            .label(self.label.clone())
            .w_full()
            .h(self.height)
            .radius(radius)
            .fill(track_color)
            .clip_rounded(radius)
            .child(bar_fill);

        if let Some(frac) = self.value {
            let pct = (frac * 100.0).round();
            track = track
                .range_value(pct as f64, 0.0, 100.0)
                .a11y_value(format!("{pct:.0}%"));
        } else {
            track = track.a11y_value("In progress").busy(true);
        }

        if let Some(ref k) = self.key {
            track = track.key(if self.show_header {
                format!("{k}-track")
            } else {
                k.clone()
            });
        }

        if !self.show_header {
            return track;
        }

        let readout = self.detail.unwrap_or_else(|| match self.value {
            Some(frac) => format!("{:.0}%", (frac * 100.0).round()),
            None => "Working…".into(),
        });

        let mut wrap = col()
            .w_full()
            .min_w(0.0)
            .gap(t.space.sy(5.0).max(3.0))
            .child(
                row()
                    .w_full()
                    .min_w(0.0)
                    .items_center()
                    .justify_between()
                    .gap(8.0)
                    .child(
                        text(self.label)
                            .font(ds.ty.small_medium)
                            .color(t.ink.body)
                            .truncate(),
                    )
                    .child(text(readout).font(ds.ty.metadata).color(t.ink.muted)),
            )
            .child(track);

        if let Some(k) = self.key {
            wrap = wrap.key(k);
        }
        wrap
    }
}

// ---------------------------------------------------------------------------
// 25. DiffFrame
// ---------------------------------------------------------------------------

/// Minimum viewer width for automatic side-by-side split diff (`web/diff.js:19` `SPLIT_FROM = 880`).
pub const DIFF_SPLIT_MIN_WIDTH: f32 = 880.0;

/// Git file change status (`web/diff.js:75` `KIND_LETTERS`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum DiffFileStatus {
    #[default]
    Modified,
    Added,
    Deleted,
    Renamed,
    Untracked,
}

impl DiffFileStatus {
    #[inline]
    pub const fn letter(self) -> &'static str {
        match self {
            Self::Modified => "M",
            Self::Added => "A",
            Self::Deleted => "D",
            Self::Renamed => "R",
            Self::Untracked => "N",
        }
    }

    #[inline]
    pub const fn tone(self) -> BadgeTone {
        match self {
            Self::Modified => BadgeTone::Accent,
            Self::Added | Self::Untracked => BadgeTone::Ok,
            Self::Deleted => BadgeTone::Err,
            Self::Renamed => BadgeTone::Warn,
        }
    }
}

/// Requested diff presentation mode (`web/diff.js:23,66-70`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum DiffLayoutMode {
    #[default]
    Auto,
    Unified,
    Split,
}

/// Concrete diff presentation after resolving [`DiffLayoutMode::Auto`] against available width.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ResolvedDiffLayout {
    Unified,
    Split,
}

impl DiffLayoutMode {
    #[inline]
    pub const fn resolve(self, available_width: f32) -> ResolvedDiffLayout {
        match self {
            Self::Unified => ResolvedDiffLayout::Unified,
            Self::Split => ResolvedDiffLayout::Split,
            Self::Auto => {
                if available_width >= DIFF_SPLIT_MIN_WIDTH {
                    ResolvedDiffLayout::Split
                } else {
                    ResolvedDiffLayout::Unified
                }
            }
        }
    }
}

/// Semantic kind of one line inside a [`DiffHunk`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DiffLineKind {
    Context,
    Added,
    Removed,
    Note,
}

/// One line inside a [`DiffHunk`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiffLine {
    pub kind: DiffLineKind,
    pub old_line: Option<u32>,
    pub new_line: Option<u32>,
    pub text: String,
}

impl DiffLine {
    pub fn context(old_line: u32, new_line: u32, text: impl Into<String>) -> Self {
        Self {
            kind: DiffLineKind::Context,
            old_line: Some(old_line),
            new_line: Some(new_line),
            text: text.into(),
        }
    }

    pub fn added(new_line: u32, text: impl Into<String>) -> Self {
        Self {
            kind: DiffLineKind::Added,
            old_line: None,
            new_line: Some(new_line),
            text: text.into(),
        }
    }

    pub fn removed(old_line: u32, text: impl Into<String>) -> Self {
        Self {
            kind: DiffLineKind::Removed,
            old_line: Some(old_line),
            new_line: None,
            text: text.into(),
        }
    }

    pub fn note(text: impl Into<String>) -> Self {
        Self {
            kind: DiffLineKind::Note,
            old_line: None,
            new_line: None,
            text: text.into(),
        }
    }
}

/// One diff hunk (`@@ -a,b +c,d @@`) with its lines.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiffHunk {
    pub header: String,
    pub lines: Vec<DiffLine>,
}

impl DiffHunk {
    pub fn new(header: impl Into<String>, lines: Vec<DiffLine>) -> Self {
        Self {
            header: header.into(),
            lines,
        }
    }
}

/// 25. State-free structured diff viewer frame supporting Unified and Split layouts,
/// semantic Pocket `--wash-ok`/`--wash-err` row tinting, line-number gutters, and accessible summaries.
pub struct DiffFrame {
    key: String,
    path: String,
    status: DiffFileStatus,
    hunks: Vec<DiffHunk>,
    layout: DiffLayoutMode,
    available_width: f32,
    trailing: Option<El>,
}

impl DiffFrame {
    pub fn new(key: impl Into<String>, path: impl Into<String>, hunks: Vec<DiffHunk>) -> Self {
        Self {
            key: key.into(),
            path: path.into(),
            status: DiffFileStatus::Modified,
            hunks,
            layout: DiffLayoutMode::Auto,
            available_width: 720.0,
            trailing: None,
        }
    }

    pub fn status(mut self, status: DiffFileStatus) -> Self {
        self.status = status;
        self
    }

    pub fn layout(mut self, layout: DiffLayoutMode, available_width: f32) -> Self {
        self.layout = layout;
        self.available_width = available_width;
        self
    }

    pub fn trailing(mut self, trailing: El) -> Self {
        self.trailing = Some(trailing);
        self
    }

    /// Counts `(additions, deletions)` across all hunks.
    pub fn change_counts(&self) -> (usize, usize) {
        let mut adds = 0;
        let mut dels = 0;
        for hunk in &self.hunks {
            for line in &hunk.lines {
                match line.kind {
                    DiffLineKind::Added => adds += 1,
                    DiffLineKind::Removed => dels += 1,
                    DiffLineKind::Context | DiffLineKind::Note => {}
                }
            }
        }
        (adds, dels)
    }

    pub fn build(self, ds: Ds<'_>) -> El {
        let t = ds.tokens;
        let hair = composite_over(t.border.hair, t.surface.code_bg);
        let (adds, dels) = self.change_counts();
        let resolved_layout = self.layout.resolve(self.available_width);
        let a11y_label = format!(
            "Diff for {}, {} additions, {} deletions",
            self.path, adds, dels
        );

        let mut header_left = row()
            .fluid()
            .items_center()
            .gap(t.space.sx(8.0).max(6.0))
            .child(
                Badge::new(self.status.letter())
                    .tone(self.status.tone())
                    .build(ds),
            )
            .child(
                text(self.path)
                    .font(ds.ty.metadata)
                    .color(t.ink.text)
                    .truncate(),
            );

        let stats = row()
            .items_center()
            .gap(6.0)
            .child(
                text(format!("+{adds}"))
                    .font(ds.ty.metadata)
                    .color(t.status.ok),
            )
            .child(
                text(format!("-{dels}"))
                    .font(ds.ty.metadata)
                    .color(t.status.err),
            );
        header_left = header_left.child(stats);

        let mut header = row()
            .w_full()
            .min_w(0.0)
            .items_center()
            .justify_between()
            .gap(8.0)
            .px(t.space.sx(12.0).max(8.0))
            .py(t.space.sy(8.0).max(5.0))
            .fill(t.surface.card)
            .child(header_left);

        if let Some(tr) = self.trailing {
            header = header.child(tr);
        }

        let add_bg = composite_over(t.status.ok_wash, t.surface.code_bg);
        let del_bg = composite_over(t.status.err_wash, t.surface.code_bg);
        let hunk_bg = composite_over(t.accent.soft, t.surface.code_bg);

        let mut body = col().w_full().min_w(0.0);

        for (h_idx, hunk) in self.hunks.into_iter().enumerate() {
            body = body.child(
                row()
                    .key(format!("{}-hunk-{h_idx}", self.key))
                    .w_full()
                    .px(t.space.sx(12.0).max(8.0))
                    .py(t.space.sy(4.0).max(3.0))
                    .fill(hunk_bg)
                    .border_sides([1.0, 0.0, 1.0, 0.0], hair)
                    .child(
                        text(hunk.header)
                            .font(ds.ty.metadata)
                            .color(t.ink.muted)
                            .truncate(),
                    ),
            );

            match resolved_layout {
                ResolvedDiffLayout::Unified => {
                    for line in hunk.lines {
                        let (bg, sign, sign_ink, text_ink) = match line.kind {
                            DiffLineKind::Added => (add_bg, "+", t.status.ok, t.ink.text),
                            DiffLineKind::Removed => (del_bg, "-", t.status.err, t.ink.text),
                            DiffLineKind::Context => {
                                (Color::TRANSPARENT, " ", t.ink.glyph, t.ink.body)
                            }
                            DiffLineKind::Note => (t.surface.panel, "\\", t.ink.muted, t.ink.muted),
                        };
                        let old_str = line.old_line.map(|n| n.to_string()).unwrap_or_default();
                        let new_str = line.new_line.map(|n| n.to_string()).unwrap_or_default();

                        body =
                            body.child(
                                row()
                                    .w_full()
                                    .min_w(0.0)
                                    .items_center()
                                    .fill(bg)
                                    .px(6.0)
                                    .py(1.0)
                                    .gap(6.0)
                                    .child(row().w(34.0).justify_end().child(
                                        text(old_str).font(ds.ty.metadata).color(t.ink.muted),
                                    ))
                                    .child(row().w(34.0).justify_end().child(
                                        text(new_str).font(ds.ty.metadata).color(t.ink.muted),
                                    ))
                                    .child(
                                        row()
                                            .w(12.0)
                                            .justify_center()
                                            .child(text(sign).font(ds.ty.metadata).color(sign_ink)),
                                    )
                                    .child(
                                        text(line.text).font(ds.ty.metadata).color(text_ink).flow(),
                                    ),
                            );
                    }
                }
                ResolvedDiffLayout::Split => {
                    for (left, right) in pair_split_lines(&hunk.lines) {
                        let render_half =
                            |opt: Option<&DiffLine>, is_right: bool| -> El {
                                match opt {
                                    Some(line) => {
                                        let (bg, sign, sign_ink, text_ink) = match line.kind {
                                            DiffLineKind::Added => {
                                                (add_bg, "+", t.status.ok, t.ink.text)
                                            }
                                            DiffLineKind::Removed => {
                                                (del_bg, "-", t.status.err, t.ink.text)
                                            }
                                            DiffLineKind::Context => {
                                                (Color::TRANSPARENT, " ", t.ink.glyph, t.ink.body)
                                            }
                                            DiffLineKind::Note => {
                                                (t.surface.panel, "\\", t.ink.muted, t.ink.muted)
                                            }
                                        };
                                        let num = if is_right {
                                            line.new_line
                                        } else {
                                            line.old_line
                                        }
                                        .map(|n| n.to_string())
                                        .unwrap_or_default();
                                        row()
                                            .grow(1.0)
                                            .min_w(0.0)
                                            .items_center()
                                            .fill(bg)
                                            .px(6.0)
                                            .py(1.0)
                                            .gap(6.0)
                                            .child(row().w(34.0).justify_end().child(
                                                text(num).font(ds.ty.metadata).color(t.ink.muted),
                                            ))
                                            .child(row().w(12.0).justify_center().child(
                                                text(sign).font(ds.ty.metadata).color(sign_ink),
                                            ))
                                            .child(
                                                text(line.text.clone())
                                                    .font(ds.ty.metadata)
                                                    .color(text_ink)
                                                    .flow(),
                                            )
                                    }
                                    None => {
                                        row().grow(1.0).min_w(0.0).fill(t.surface.panel.alpha(0.45))
                                    }
                                }
                            };

                        body = body.child(
                            row()
                                .w_full()
                                .min_w(0.0)
                                .child(
                                    render_half(left, false)
                                        .border_sides([0.0, 1.0, 0.0, 0.0], hair),
                                )
                                .child(render_half(right, true)),
                        );
                    }
                }
            }
        }

        col()
            .key(self.key)
            .role("region")
            .label(a11y_label)
            .w_full()
            .min_w(0.0)
            .radius(t.radius.card)
            .fill(t.surface.code_bg)
            .border(1.0, hair)
            .clip_rounded(t.radius.card)
            .child(header)
            .child(el().w_full().h(1.0).fill(hair))
            .child(body)
    }
}

/// Pairs consecutive removed/added lines side by side for [`ResolvedDiffLayout::Split`].
fn pair_split_lines(lines: &[DiffLine]) -> Vec<(Option<&DiffLine>, Option<&DiffLine>)> {
    let mut pairs = Vec::with_capacity(lines.len());
    let mut i = 0;
    while i < lines.len() {
        match lines[i].kind {
            DiffLineKind::Context | DiffLineKind::Note => {
                pairs.push((Some(&lines[i]), Some(&lines[i])));
                i += 1;
            }
            DiffLineKind::Removed => {
                let del_start = i;
                while i < lines.len() && lines[i].kind == DiffLineKind::Removed {
                    i += 1;
                }
                let add_start = i;
                while i < lines.len() && lines[i].kind == DiffLineKind::Added {
                    i += 1;
                }
                let dels = &lines[del_start..add_start];
                let adds = &lines[add_start..i];
                let max_len = dels.len().max(adds.len());
                for k in 0..max_len {
                    pairs.push((dels.get(k), adds.get(k)));
                }
            }
            DiffLineKind::Added => {
                pairs.push((None, Some(&lines[i])));
                i += 1;
            }
        }
    }
    pairs
}
