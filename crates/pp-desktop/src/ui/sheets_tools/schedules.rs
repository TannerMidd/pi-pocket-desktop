use std::time::{SystemTime, UNIX_EPOCH};

use pp_protocol::types::{
    ConversationId, NewSchedule, RepeatWindow, ScheduleChange, ScheduleItem, ScheduleRepeat,
};
use pp_state::AppAction;
use rune::{Color, El, ScrollSpec, TextEdit, Tx, col, el, row, text};
use rune_kit::{Kit, TextInput};

use crate::app_state::DesktopState;
use crate::text_flow::TextFlow;
use crate::theme_kit::{PocketScrollBar, PocketTokens};
use crate::ui::icons;
use crate::ui::sheets_settings::widgets::{
    badge_pill, badge_pill_icon, choice_pill, compact_btn, compact_icon_btn,
    danger_compact_icon_btn, modal_header, primary_icon_btn, secondary_btn, segment_item,
    segmented_container, sheet_button, sheet_toggle, toggle_row,
};
use crate::worker::BackendCommand;
use crate::worker::cmd_schedules::{
    TzData, civil_from_days, days_from_civil, device_iana_zone, format_countdown, format_date_ymd,
    format_next_run, format_time_hm, local_datetime, local_tz, next_clock_ms, next_in_window_ms,
    parse_date_ymd, parse_time_hm, zoned_to_unix_ms,
};

use super::widgets::{checkbox_box, empty_modal_body};

const DAY_LETTERS: [&str; 7] = ["S", "M", "T", "W", "T", "F", "S"];
const DAY_NAMES: [&str; 7] = [
    "Sunday",
    "Monday",
    "Tuesday",
    "Wednesday",
    "Thursday",
    "Friday",
    "Saturday",
];
const DAY_SHORT: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
const EVERY_DAY: [bool; 7] = [true; 7];
const WEEKDAYS: [bool; 7] = [false, true, true, true, true, true, false];
const WEEKENDS: [bool; 7] = [true, false, false, false, false, false, true];

// ---------------------------------------------------------------------------
// State for the Schedules Sheet & Structured Editor (B2-27b)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum ScheduleKind {
    #[default]
    Once,
    Days,
    Interval,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum RepeatUnit {
    Minutes,
    #[default]
    Hours,
    Days,
}

impl RepeatUnit {
    fn multiplier_minutes(self) -> u32 {
        match self {
            Self::Minutes => 1,
            Self::Hours => 60,
            Self::Days => 1440,
        }
    }

    fn label(self, singular: bool) -> &'static str {
        match (self, singular) {
            (Self::Minutes, true) => "minute",
            (Self::Minutes, false) => "minutes",
            (Self::Hours, true) => "hour",
            (Self::Hours, false) => "hours",
            (Self::Days, true) => "day",
            (Self::Days, false) => "days",
        }
    }
}

/// Editable fields of the structured schedule editor (stored directly on `SchedulesSheetState`
/// so `TextInput::on_edit` callbacks always return a valid `&mut TextEdit`).
#[derive(Debug, Clone, Default)]
pub(crate) struct ScheduleEditorDraft {
    pub conv_id: ConversationId,
    pub editing_id: Option<String>,
    pub original: Option<ScheduleItem>,
    pub kind: ScheduleKind,
    pub text: TextEdit,
    pub compact_before: bool,
    pub date: TextEdit,
    pub time: TextEdit,
    pub at: TextEdit,
    pub amount: TextEdit,
    pub unit: RepeatUnit,
    pub window_on: bool,
    pub window_from: TextEdit,
    pub window_to: TextEdit,
    pub days: [bool; 7],
    pub saving: bool,
    pub error: Option<String>,
    pub confirm_delete: bool,
}

impl ScheduleEditorDraft {
    fn set_text_edit(edit: &mut TextEdit, value: String) {
        edit.clear();
        edit.insert(&value);
    }

    fn new_draft(cid: ConversationId, now_ms: u64, tz: &TzData) -> Self {
        let soon_ms = ((now_ms + 60 * 60_000).div_ceil(300_000)) * 300_000;
        let dt = local_datetime(soon_ms, tz);
        let mut draft = Self {
            conv_id: cid,
            editing_id: None,
            original: None,
            kind: ScheduleKind::Once,
            compact_before: false,
            unit: RepeatUnit::Hours,
            window_on: false,
            days: WEEKDAYS,
            saving: false,
            error: None,
            confirm_delete: false,
            ..Self::default()
        };
        Self::set_text_edit(&mut draft.date, format_date_ymd(dt));
        Self::set_text_edit(&mut draft.time, format_time_hm(dt));
        Self::set_text_edit(&mut draft.at, format_time_hm(dt));
        Self::set_text_edit(&mut draft.amount, "1".to_string());
        Self::set_text_edit(&mut draft.window_from, "09:00".to_string());
        Self::set_text_edit(&mut draft.window_to, "17:00".to_string());
        draft
    }

    fn from_schedule(cid: ConversationId, item: &ScheduleItem, now_ms: u64, tz: &TzData) -> Self {
        let parsed_every = parse_item_every(item);
        let base_next = if item.next > 0 {
            item.next
        } else {
            ((now_ms + 60 * 60_000).div_ceil(300_000)) * 300_000
        };
        let dt = local_datetime(base_next, tz);
        let default_time = format_time_hm(dt);

        let (kind, minutes, at_str, window_on, from_str, to_str, days) = match &parsed_every {
            None => (
                ScheduleKind::Once,
                60u32,
                default_time.clone(),
                false,
                "09:00".to_string(),
                "17:00".to_string(),
                WEEKDAYS,
            ),
            Some(ScheduleRepeat::Every { minutes, window }) => {
                if let Some(w) = window {
                    let d = w
                        .days
                        .as_deref()
                        .map(days_vec_to_mask)
                        .unwrap_or(EVERY_DAY);
                    (
                        ScheduleKind::Interval,
                        *minutes,
                        default_time.clone(),
                        true,
                        w.from.clone(),
                        w.to.clone(),
                        d,
                    )
                } else {
                    (
                        ScheduleKind::Interval,
                        *minutes,
                        default_time.clone(),
                        false,
                        "09:00".to_string(),
                        "17:00".to_string(),
                        WEEKDAYS,
                    )
                }
            }
            Some(ScheduleRepeat::At { at, days }) => {
                let d = days
                    .as_deref()
                    .map(days_vec_to_mask)
                    .unwrap_or(EVERY_DAY);
                (
                    ScheduleKind::Days,
                    60u32,
                    at.clone(),
                    false,
                    "09:00".to_string(),
                    "17:00".to_string(),
                    d,
                )
            }
        };

        let unit = if minutes.is_multiple_of(1440) {
            RepeatUnit::Days
        } else if minutes.is_multiple_of(60) {
            RepeatUnit::Hours
        } else {
            RepeatUnit::Minutes
        };
        let amount = (minutes / unit.multiplier_minutes()).max(1);

        let mut draft = Self {
            conv_id: cid,
            editing_id: Some(item.id.clone()),
            original: Some(item.clone()),
            kind,
            compact_before: item.compact_before == Some(true),
            unit,
            window_on,
            days,
            saving: false,
            error: None,
            confirm_delete: false,
            ..Self::default()
        };
        Self::set_text_edit(&mut draft.text, item.text.clone());
        Self::set_text_edit(&mut draft.date, format_date_ymd(dt));
        Self::set_text_edit(&mut draft.time, default_time);
        Self::set_text_edit(&mut draft.at, at_str);
        Self::set_text_edit(&mut draft.amount, amount.to_string());
        Self::set_text_edit(&mut draft.window_from, from_str);
        Self::set_text_edit(&mut draft.window_to, to_str);
        draft
    }
}

/// UI state for the Schedules modal (editor, cancel confirm, and deterministic test clock hooks).
#[derive(Debug, Clone, Default)]
pub(crate) struct SchedulesSheetState {
    pub editor_open: bool,
    pub draft: ScheduleEditorDraft,
    /// Schedule row currently awaiting cancel confirmation `(conv_id, schedule_id)` (X-09).
    pub confirm_cancel: Option<(ConversationId, String)>,
    #[cfg(test)]
    pub test_now_ms: Option<u64>,
    #[cfg(test)]
    pub test_tz: Option<TzData>,
}

impl SchedulesSheetState {
    pub(crate) fn is_editing_conv(&self, conv_id: ConversationId) -> bool {
        self.editor_open && self.draft.conv_id == conv_id
    }

    pub(crate) fn close_editor(&mut self) {
        self.editor_open = false;
        self.draft.saving = false;
        self.draft.error = None;
        self.draft.confirm_delete = false;
    }

    pub(crate) fn on_save_failed(&mut self, error: String) {
        self.draft.saving = false;
        self.draft.error = Some(error);
    }
}

fn current_now_ms(s: &DesktopState) -> u64 {
    #[cfg(test)]
    if let Some(fixed) = s.schedules_ui.test_now_ms {
        return fixed;
    }
    let local_now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0);
    s.app.seen_clock.server_now(local_now).unwrap_or(local_now)
}

fn active_tz(_s: &DesktopState) -> TzData {
    #[cfg(test)]
    if let Some(ref tz) = _s.schedules_ui.test_tz {
        return tz.clone();
    }
    local_tz().clone()
}

fn parse_item_every(item: &ScheduleItem) -> Option<ScheduleRepeat> {
    item.every
        .as_ref()
        .and_then(|v| serde_json::from_value::<ScheduleRepeat>(v.clone()).ok())
}

fn days_vec_to_mask(days: &[u8]) -> [bool; 7] {
    let mut mask = [false; 7];
    for &d in days {
        if (d as usize) < 7 {
            mask[d as usize] = true;
        }
    }
    mask
}

fn mask_to_days_vec(mask: &[bool; 7]) -> Vec<u8> {
    mask.iter()
        .enumerate()
        .filter_map(|(idx, &on)| on.then_some(idx as u8))
        .collect()
}

fn days_text(mask: &[bool; 7]) -> String {
    if *mask == EVERY_DAY {
        return "Every day".to_string();
    }
    if *mask == WEEKDAYS {
        return "Weekdays".to_string();
    }
    if *mask == WEEKENDS {
        return "Weekends".to_string();
    }
    mask.iter()
        .enumerate()
        .filter_map(|(i, &on)| on.then_some(DAY_SHORT[i]))
        .collect::<Vec<_>>()
        .join(", ")
}

fn is_schedule_paused(item: &ScheduleItem) -> bool {
    item.paused
        .as_ref()
        .is_some_and(|v| !v.is_null() && v.as_bool() != Some(false))
}

struct ComputedTiming {
    next_preview_ms: Option<u64>,
    send_next: Option<u64>,
    send_every: Option<ScheduleRepeat>,
    send_zone: Option<String>,
}

fn compute_timing(draft: &ScheduleEditorDraft, now_ms: u64, tz: &TzData) -> ComputedTiming {
    let orig = draft.original.as_ref();
    let orig_every = orig.and_then(parse_item_every);
    let dev_zone = device_iana_zone();

    match draft.kind {
        ScheduleKind::Once => {
            let parsed_dt = parse_date_ymd(&draft.date.text)
                .zip(parse_time_hm(&draft.time.text))
                .and_then(|((y, m, d), (hh, mm))| zoned_to_unix_ms(y, m, d, hh, mm, tz));

            let same_once = orig.is_some_and(|o| {
                orig_every.is_none()
                    && o.next > 0
                    && format_date_ymd(local_datetime(o.next, tz)) == draft.date.text.trim()
                    && format_time_hm(local_datetime(o.next, tz)) == draft.time.text.trim()
            });

            let next = if same_once {
                orig.map(|o| o.next)
            } else {
                parsed_dt
            };
            let send_zone = if orig.is_none() || !same_once {
                dev_zone
            } else {
                None
            };
            ComputedTiming {
                next_preview_ms: next,
                send_next: next,
                send_every: None,
                send_zone,
            }
        }
        ScheduleKind::Interval => {
            let amount: u32 = draft.amount.text.trim().parse().unwrap_or(0);
            let minutes = amount.saturating_mul(draft.unit.multiplier_minutes());
            if draft.window_on {
                let from_str = draft.window_from.text.trim().to_string();
                let to_str = draft.window_to.text.trim().to_string();
                let days_vec = mask_to_days_vec(&draft.days);
                let days_opt = if days_vec.len() == 7 {
                    None
                } else {
                    Some(days_vec)
                };
                let window = RepeatWindow {
                    from: from_str.clone(),
                    to: to_str.clone(),
                    days: days_opt.clone(),
                };
                let every = ScheduleRepeat::Every {
                    minutes,
                    window: Some(window.clone()),
                };
                let same_window = matches!(
                    &orig_every,
                    Some(ScheduleRepeat::Every {
                        window: Some(ow),
                        ..
                    }) if ow.from == window.from
                        && ow.to == window.to
                        && ow.days.as_deref().unwrap_or(&[]) == window.days.as_deref().unwrap_or(&[])
                );
                let preview = parse_time_hm(&from_str)
                    .zip(parse_time_hm(&to_str))
                    .and_then(|(f, t)| next_in_window_ms(minutes, f, t, &draft.days, now_ms, tz));
                let send_zone = if orig.is_some() && same_window {
                    None
                } else {
                    dev_zone
                };
                ComputedTiming {
                    next_preview_ms: preview,
                    send_next: None,
                    send_every: Some(every),
                    send_zone,
                }
            } else {
                let every = ScheduleRepeat::Every {
                    minutes,
                    window: None,
                };
                let keeps_next = orig.is_some_and(|o| {
                    matches!(
                        &orig_every,
                        Some(ScheduleRepeat::Every {
                            minutes: om,
                            window: None,
                        }) if *om == minutes
                    ) && o.next > now_ms
                });
                let next_preview = if keeps_next {
                    orig.map(|o| o.next)
                } else if minutes > 0 {
                    Some(now_ms.saturating_add(u64::from(minutes) * 60_000))
                } else {
                    None
                };
                let send_next = if keeps_next {
                    orig.map(|o| o.next)
                } else {
                    None
                };
                let send_zone = if orig.is_none() { dev_zone } else { None };
                ComputedTiming {
                    next_preview_ms: next_preview,
                    send_next,
                    send_every: Some(every),
                    send_zone,
                }
            }
        }
        ScheduleKind::Days => {
            let at_str = draft.at.text.trim().to_string();
            let days_vec = mask_to_days_vec(&draft.days);
            let days_opt = if days_vec.len() == 7 {
                None
            } else {
                Some(days_vec)
            };
            let every = ScheduleRepeat::At {
                at: at_str.clone(),
                days: days_opt.clone(),
            };
            let same_days = matches!(
                &orig_every,
                Some(ScheduleRepeat::At { at: oa, days: od })
                    if *oa == at_str
                        && od.as_deref().unwrap_or(&[]) == days_opt.as_deref().unwrap_or(&[])
            );
            let preview = if same_days && orig.is_some_and(|o| o.next > now_ms) {
                orig.map(|o| o.next)
            } else {
                parse_time_hm(&at_str)
                    .and_then(|(hh, mm)| next_clock_ms(hh, mm, &draft.days, now_ms, tz))
            };
            let send_zone = if orig.is_some() && same_days {
                None
            } else {
                dev_zone
            };
            ComputedTiming {
                next_preview_ms: preview,
                send_next: None,
                send_every: Some(every),
                send_zone,
            }
        }
    }
}

fn validate_timing(
    draft: &ScheduleEditorDraft,
    timing: &ComputedTiming,
    now_ms: u64,
    shortest_minutes: u32,
) -> Option<String> {
    match draft.kind {
        ScheduleKind::Once => match timing.next_preview_ms {
            None => Some("Pick a date (YYYY-MM-DD) and time (HH:MM).".to_string()),
            Some(ms) if ms <= now_ms => Some("That time has passed.".to_string()),
            Some(_) => None,
        },
        ScheduleKind::Interval => {
            let amount: u32 = draft.amount.text.trim().parse().unwrap_or(0);
            let minutes = amount.saturating_mul(draft.unit.multiplier_minutes());
            if minutes < 1 {
                return Some("Say how often (a whole number >= 1).".to_string());
            }
            if minutes < shortest_minutes {
                let unit = if shortest_minutes == 1 {
                    "minute"
                } else {
                    "minutes"
                };
                return Some(format!(
                    "It can repeat at most every {shortest_minutes} {unit}."
                ));
            }
            if draft.window_on {
                let f = parse_time_hm(&draft.window_from.text);
                let t = parse_time_hm(&draft.window_to.text);
                if f.is_none() || t.is_none() {
                    return Some("Pick start and end times (HH:MM).".to_string());
                }
                if f == t {
                    return Some("The window must end at another time than it starts.".to_string());
                }
                if !draft.days.iter().any(|&on| on) {
                    return Some("Pick at least one day.".to_string());
                }
            }
            None
        }
        ScheduleKind::Days => {
            if parse_time_hm(&draft.at.text).is_none() {
                return Some("Pick a time of day (HH:MM).".to_string());
            }
            if !draft.days.iter().any(|&on| on) {
                return Some("Pick at least one day.".to_string());
            }
            None
        }
    }
}

fn validate_draft(
    draft: &ScheduleEditorDraft,
    timing: &ComputedTiming,
    now_ms: u64,
    shortest_minutes: u32,
) -> Option<String> {
    if draft.text.text.trim().is_empty() {
        return Some("Say what Pi should get.".to_string());
    }
    validate_timing(draft, timing, now_ms, shortest_minutes)
}

// ---------------------------------------------------------------------------
// Schedules Modal View
// ---------------------------------------------------------------------------

pub fn render_schedules_modal(s: &DesktopState, k: &Kit) -> El {
    let t = k.ext::<PocketTokens>();
    let Some(room) = s.app.active_room() else {
        return col()
            .key("schedules-modal-empty")
            .w_full()
            .child(modal_header(
                "schedules",
                &icons::CLOCK,
                "Schedules",
                None,
                None,
                k,
                &t,
            ))
            .child(empty_modal_body(
                "No active session",
                "Open a session to schedule recurring or delayed prompts.",
                k,
                &t,
            ));
    };

    let cid = room.header.id;
    let now_ms = current_now_ms(s);
    let tz = active_tz(s);

    let active_count = room
        .schedules
        .iter()
        .filter(|sched| !is_schedule_paused(sched))
        .count();
    let paused_count = room.schedules.len().saturating_sub(active_count);
    let subtitle = if paused_count > 0 {
        format!(
            "{} · {} scheduled · {} paused",
            room.display_title(),
            active_count,
            paused_count
        )
    } else {
        format!("{} · {} scheduled", room.display_title(), active_count)
    };

    let editor_open_for_room =
        s.schedules_ui.editor_open && s.schedules_ui.draft.conv_id == cid;

    let new_header_btn = (!editor_open_for_room).then(|| {
        primary_icon_btn(
            "sched-new-btn",
            &icons::PLUS,
            13.5,
            "New schedule",
            k,
            &t,
            move |st| {
                let now = current_now_ms(st);
                let tz = active_tz(st);
                st.schedules_ui.confirm_cancel = None;
                st.schedules_ui.draft = ScheduleEditorDraft::new_draft(cid, now, &tz);
                st.schedules_ui.editor_open = true;
            },
        )
    });

    let header = modal_header(
        "schedules",
        &icons::CLOCK,
        "Schedules",
        Some(&subtitle),
        new_header_btn,
        k,
        &t,
    );

    let mut body = col()
        .key("sched-body-inner")
        .w_full()
        .min_w(0.0)
        .padding(28.0)
        .gap(18.0);

    if editor_open_for_room {
        body = body.child(render_schedule_editor(s, room, cid, now_ms, &tz, k, &t));
    } else {
        body = body.child(render_quick_add_bar(s, cid, k, &t));
    }

    if room.schedules.is_empty() && !editor_open_for_room {
        body = body.child(
            col()
                .key("sched-empty-list")
                .w_full()
                .py(28.0)
                .gap(4.0)
                .center()
                .child(
                    text("No schedules for this session yet.")
                        .font(k.ty.ui_medium)
                        .color(t.muted),
                )
                .child(
                    text("Scheduled messages run even when nobody is here.")
                        .font(k.ty.small)
                        .color(t.faint),
                ),
        );
    } else if !room.schedules.is_empty() {
        let mut list = col().key("sched-list").w_full().min_w(0.0).gap(12.0);
        for (idx, sched) in room.schedules.iter().enumerate() {
            let confirming_cancel = s
                .schedules_ui
                .confirm_cancel
                .as_ref()
                .is_some_and(|(c, sid)| *c == cid && sid == &sched.id);
            let is_being_edited = editor_open_for_room
                && s.schedules_ui.draft.editing_id.as_deref() == Some(sched.id.as_str());
            list = list.child(render_schedule_row(
                cid,
                idx,
                sched,
                now_ms,
                &tz,
                confirming_cancel,
                is_being_edited,
                k,
                &t,
            ));
        }
        body = body.child(list);
    }

    let scroll_body = col()
        .key("sched-list-scroll")
        .w_full()
        .max_h(640.0)
        .shrink()
        .min_h(0.0)
        .scroll(ScrollSpec::default())
        .child(body)
        .pocket_scroll_bar(k);

    col()
        .key("schedules-modal-card")
        .w_full()
        .min_h(0.0)
        .child(header)
        .child(scroll_body)
}

fn render_quick_add_bar(s: &DesktopState, cid: ConversationId, k: &Kit, t: &PocketTokens) -> El {
    let when_input = TextInput::new(&s.schedule_when_edit)
        .placeholder("Quick add: e.g. in 2h check the deploy")
        .width(None)
        .height(40.0)
        .autofocus()
        .on_edit(|st: &mut DesktopState| &mut st.schedule_when_edit)
        .on_submit(move |st: &mut DesktopState, _tx: &mut Tx| {
            submit_quick_schedule(st, cid);
        })
        .build(k);

    let compact_body = row()
        .key("sched-compact-toggle")
        .min_h(38.0)
        .px(8.0)
        .py(4.0)
        .gap(7.0)
        .items_center()
        .radius(t.r_row)
        .hover_fill(k.c.hover)
        .child(checkbox_box(s.schedule_compact_before, k, t).a11y_hidden())
        .child(
            text("Compact before each run")
                .font(k.ty.small)
                .color(t.body),
        );
    let compact_toggle = sheet_toggle(
        compact_body,
        "Compact before each run",
        None,
        s.schedule_compact_before,
        k,
        |st: &mut DesktopState| {
            st.schedule_compact_before = !st.schedule_compact_before;
        },
    );

    let quick_empty = s.schedule_when_edit.text.trim().is_empty();
    let add_btn_body = row()
        .key("sched-create-btn")
        .min_h(40.0)
        .px(16.0)
        .py(6.0)
        .gap(6.0)
        .items_center()
        .radius(t.r_control)
        .fill(t.brand_fill)
        .child(icons::svg(&icons::PLUS, 13.5, t.brand_fill_ink).a11y_hidden())
        .child(
            text("Schedule")
                .font(k.ty.small_medium)
                .color(t.brand_fill_ink),
        );
    let create_btn = sheet_button(add_btn_body, "Schedule", quick_empty, k, move |st| {
        submit_quick_schedule(st, cid);
    });

    col()
        .key("sched-form")
        .w_full()
        .min_w(0.0)
        .padding(16.0)
        .gap(12.0)
        .radius(k.ext::<pp_design::DesignTokens>().radius.card)
        .fill(t.card)
        .border(1.0, t.hair_strong)
        .child(
            row()
                .w_full()
                .min_w(0.0)
                .gap(12.0)
                .items_center()
                .child(
                    el().key("sched-input-slot")
                        .grow(1.0)
                        .min_w(0.0)
                        .child(when_input),
                )
                .child(create_btn),
        )
        .child(row().w_full().items_center().child(compact_toggle))
}

#[allow(clippy::too_many_arguments)]
fn render_schedule_editor(
    s: &DesktopState,
    room: &pp_state::RoomState,
    cid: ConversationId,
    now_ms: u64,
    tz: &TzData,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let draft = &s.schedules_ui.draft;
    let is_edit = draft.editing_id.is_some();
    let title = if is_edit {
        "Edit schedule"
    } else {
        "New schedule"
    };

    let shortest_minutes = s
        .app
        .server_meta
        .extra
        .get("scheduleRepeatMinutes")
        .and_then(|v| v.as_u64())
        .and_then(|n| u32::try_from(n).ok())
        .filter(|&n| n >= 1)
        .unwrap_or(1);

    let live_item = draft
        .editing_id
        .as_deref()
        .and_then(|id| room.schedules.iter().find(|it| it.id == id));
    let version_changed = draft.original.as_ref().is_some_and(|orig| {
        live_item.is_some_and(|live| orig.version.is_some() && orig.version != live.version)
    });

    let timing = compute_timing(draft, now_ms, tz);
    let time_wrong = validate_timing(draft, &timing, now_ms, shortest_minutes);
    let wrong = validate_draft(draft, &timing, now_ms, shortest_minutes);

    let mut card = col()
        .key("sched-editor")
        .w_full()
        .min_w(0.0)
        .padding(18.0)
        .gap(14.0)
        .radius(k.ext::<pp_design::DesignTokens>().radius.card)
        .fill(t.card)
        .border(1.0, t.brand.alpha(0.42))
        .child(
            row()
                .key("sched-ed-title-row")
                .w_full()
                .items_center()
                .gap(8.0)
                .child(icons::svg(&icons::EDIT, 13.5, t.brand).a11y_hidden())
                .child(text(title).font(k.ty.ui_medium).color(t.text)),
        );

    if version_changed {
        card = card.child(
            row()
                .key("sched-ed-version-warn")
                .w_full()
                .min_w(0.0)
                .px(10.0)
                .py(7.0)
                .gap(6.0)
                .items_center()
                .radius(t.r_card)
                .fill(t.warn_soft)
                .border(1.0, t.warn.alpha(0.45))
                .child(icons::svg(&icons::RELOAD, 13.0, t.warn).a11y_hidden())
                .child(
                    text("Someone else edited this schedule while you did. Cancel and open it again to see it.")
                        .font(k.ty.small)
                        .color(t.warn)
                        .flow(),
                ),
        );
    }

    // Message to Pi
    let message_field = col()
        .key("sched-ed-msg-field")
        .w_full()
        .min_w(0.0)
        .gap(8.0)
        .child(text("Message to Pi").font(k.ty.small_medium).color(t.muted))
        .child(
            el().key("sched-ed-msg-slot").w_full().min_w(0.0).child(
                TextInput::new(&draft.text)
                    .placeholder("What should Pi do then?")
                    .width(None)
                    .height(40.0)
                    .on_edit(|st: &mut DesktopState| &mut st.schedules_ui.draft.text)
                    .build(k),
            ),
        );
    card = card.child(message_field);

    // When segmented control
    let when_segments = segmented_container(t)
        .key("sched-ed-kind-seg")
        .child(segment_item(
            "sched-ed-kind-once",
            "Once",
            draft.kind == ScheduleKind::Once,
            k,
            t,
            |st| {
                st.schedules_ui.draft.kind = ScheduleKind::Once;
                st.schedules_ui.draft.error = None;
            },
        ))
        .child(segment_item(
            "sched-ed-kind-days",
            "On days",
            draft.kind == ScheduleKind::Days,
            k,
            t,
            |st| {
                st.schedules_ui.draft.kind = ScheduleKind::Days;
                st.schedules_ui.draft.error = None;
            },
        ))
        .child(segment_item(
            "sched-ed-kind-interval",
            "Every…",
            draft.kind == ScheduleKind::Interval,
            k,
            t,
            |st| {
                st.schedules_ui.draft.kind = ScheduleKind::Interval;
                if st.schedules_ui.draft.window_on
                    && !st.schedules_ui.draft.days.iter().any(|&on| on)
                {
                    st.schedules_ui.draft.days = EVERY_DAY;
                }
                st.schedules_ui.draft.error = None;
            },
        ));

    card = card.child(
        row()
            .key("sched-ed-when-row")
            .w_full()
            .gap(10.0)
            .items_center()
            .flex_wrap()
            .child(text("When").font(k.ty.small_medium).color(t.muted))
            .child(when_segments),
    );

    // Mode-specific fields
    match draft.kind {
        ScheduleKind::Once => {
            let date_input = col()
                .key("sched-ed-date-col")
                .grow(1.0)
                .min_w(130.0)
                .gap(4.0)
                .child(text("Date (YYYY-MM-DD)").font(k.ty.small).color(t.muted))
                .child(
                    TextInput::new(&draft.date)
                        .placeholder("YYYY-MM-DD")
                        .width(None)
                        .height(40.0)
                        .on_edit(|st: &mut DesktopState| &mut st.schedules_ui.draft.date)
                        .build(k),
                );
            let time_input = col()
                .key("sched-ed-time-col")
                .grow(1.0)
                .min_w(100.0)
                .gap(4.0)
                .child(text("Time (HH:MM)").font(k.ty.small).color(t.muted))
                .child(
                    TextInput::new(&draft.time)
                        .placeholder("HH:MM")
                        .width(None)
                        .height(40.0)
                        .on_edit(|st: &mut DesktopState| &mut st.schedules_ui.draft.time)
                        .build(k),
                );

            let chips = row()
                .key("sched-ed-once-chips")
                .w_full()
                .gap(6.0)
                .flex_wrap()
                .child(compact_btn(
                    "sched-ed-quick-30m",
                    "in 30m",
                    k,
                    t,
                    |st| apply_quick_once_offset(st, 30 * 60_000),
                ))
                .child(compact_btn(
                    "sched-ed-quick-2h",
                    "in 2h",
                    k,
                    t,
                    |st| apply_quick_once_offset(st, 2 * 60 * 60_000),
                ))
                .child(compact_btn(
                    "sched-ed-quick-tomorrow9",
                    "tomorrow 09:00",
                    k,
                    t,
                    apply_quick_tomorrow_nine,
                ));

            card = card.child(
                col()
                    .key("sched-ed-once-section")
                    .w_full()
                    .min_w(0.0)
                    .gap(8.0)
                    .child(
                        row()
                            .w_full()
                            .min_w(0.0)
                            .gap(8.0)
                            .flex_wrap()
                            .child(date_input)
                            .child(time_input),
                    )
                    .child(chips),
            );
        }
        ScheduleKind::Days => {
            let at_row = row()
                .key("sched-ed-at-row")
                .w_full()
                .min_w(0.0)
                .gap(8.0)
                .items_center()
                .child(text("At (HH:MM)").font(k.ty.small).color(t.muted))
                .child(
                    el().key("sched-ed-at-slot").w(110.0).child(
                        TextInput::new(&draft.at)
                            .placeholder("09:00")
                            .width(None)
                            .height(40.0)
                            .on_edit(|st: &mut DesktopState| &mut st.schedules_ui.draft.at)
                            .build(k),
                    ),
                );
            card = card.child(
                col()
                    .key("sched-ed-days-section")
                    .w_full()
                    .min_w(0.0)
                    .gap(8.0)
                    .child(at_row)
                    .child(render_day_picker(&draft.days, k, t)),
            );
        }
        ScheduleKind::Interval => {
            let amount_val: u32 = draft.amount.text.trim().parse().unwrap_or(0);
            let singular = amount_val == 1;

            let unit_seg = segmented_container(t)
                .key("sched-ed-unit-seg")
                .child(segment_item(
                    "sched-ed-unit-minutes",
                    RepeatUnit::Minutes.label(singular),
                    draft.unit == RepeatUnit::Minutes,
                    k,
                    t,
                    |st| st.schedules_ui.draft.unit = RepeatUnit::Minutes,
                ))
                .child(segment_item(
                    "sched-ed-unit-hours",
                    RepeatUnit::Hours.label(singular),
                    draft.unit == RepeatUnit::Hours,
                    k,
                    t,
                    |st| st.schedules_ui.draft.unit = RepeatUnit::Hours,
                ))
                .child(segment_item(
                    "sched-ed-unit-days",
                    RepeatUnit::Days.label(singular),
                    draft.unit == RepeatUnit::Days,
                    k,
                    t,
                    |st| st.schedules_ui.draft.unit = RepeatUnit::Days,
                ));

            let every_row = row()
                .key("sched-ed-every-row")
                .w_full()
                .min_w(0.0)
                .gap(8.0)
                .items_center()
                .flex_wrap()
                .child(text("Every").font(k.ty.small_medium).color(t.muted))
                .child(
                    el().key("sched-ed-amount-slot").w(76.0).child(
                        TextInput::new(&draft.amount)
                            .placeholder("1")
                            .width(None)
                            .height(40.0)
                            .on_edit(|st: &mut DesktopState| &mut st.schedules_ui.draft.amount)
                            .build(k),
                    ),
                )
                .child(unit_seg);

            let window_toggle = toggle_row(
                "sched-ed-window-toggle",
                "Only between",
                "Restrict repeating runs to specific hours and days of the week.",
                draft.window_on,
                k,
                t,
                |st| {
                    st.schedules_ui.draft.window_on = !st.schedules_ui.draft.window_on;
                    if st.schedules_ui.draft.window_on
                        && !st.schedules_ui.draft.days.iter().any(|&on| on)
                    {
                        st.schedules_ui.draft.days = EVERY_DAY;
                    }
                },
            );

            let mut interval_col = col()
                .key("sched-ed-interval-section")
                .w_full()
                .min_w(0.0)
                .gap(8.0)
                .child(every_row)
                .child(window_toggle);

            if draft.window_on {
                let window_times = row()
                    .key("sched-ed-window-times")
                    .w_full()
                    .min_w(0.0)
                    .gap(8.0)
                    .items_center()
                    .flex_wrap()
                    .child(text("From").font(k.ty.small).color(t.muted))
                    .child(
                        el().key("sched-ed-from-slot").w(96.0).child(
                            TextInput::new(&draft.window_from)
                                .placeholder("09:00")
                                .width(None)
                                .height(40.0)
                                .on_edit(|st: &mut DesktopState| {
                                    &mut st.schedules_ui.draft.window_from
                                })
                                .build(k),
                        ),
                    )
                    .child(text("to").font(k.ty.small).color(t.muted))
                    .child(
                        el().key("sched-ed-to-slot").w(96.0).child(
                            TextInput::new(&draft.window_to)
                                .placeholder("17:00")
                                .width(None)
                                .height(40.0)
                                .on_edit(|st: &mut DesktopState| {
                                    &mut st.schedules_ui.draft.window_to
                                })
                                .build(k),
                        ),
                    );
                interval_col = interval_col
                    .child(window_times)
                    .child(render_day_picker(&draft.days, k, t));
            }

            card = card.child(interval_col);
        }
    }

    // Compact before each run (for repeating schedules)
    if draft.kind != ScheduleKind::Once {
        card = card.child(
            el().key("sched-ed-compact-wrap").w_full().child(toggle_row(
                "sched-ed-compact-toggle",
                "Compact before each run",
                "Summarizes older messages before each run.",
                draft.compact_before,
                k,
                t,
                |st| {
                    st.schedules_ui.draft.compact_before = !st.schedules_ui.draft.compact_before;
                },
            )),
        );
    }

    // Live preview / validation line
    let preview_el = if let Some(ref err_msg) = time_wrong {
        row()
            .key("sched-ed-preview")
            .w_full()
            .min_w(0.0)
            .px(10.0)
            .py(7.0)
            .gap(6.0)
            .items_center()
            .radius(t.r_card)
            .fill(t.err_soft)
            .border(1.0, t.err.alpha(0.35))
            .child(icons::svg(&icons::ALERT, 13.0, t.err).a11y_hidden())
            .child(text(err_msg).font(k.ty.small).color(t.err).flow())
    } else {
        let prefix = match draft.kind {
            ScheduleKind::Days => format!("{} at {} · ", days_text(&draft.days), draft.at.text.trim()),
            ScheduleKind::Interval if draft.window_on => format!(
                "{}, {} to {} · ",
                days_text(&draft.days),
                draft.window_from.text.trim(),
                draft.window_to.text.trim()
            ),
            _ => String::new(),
        };
        let next_part = match timing.next_preview_ms {
            Some(ms) => format!(
                "{} ({})",
                format_next_run(ms, now_ms, tz),
                format_countdown(ms, now_ms)
            ),
            None => "next: —".to_string(),
        };
        row()
            .key("sched-ed-preview")
            .w_full()
            .min_w(0.0)
            .px(10.0)
            .py(7.0)
            .gap(6.0)
            .items_center()
            .radius(t.r_card)
            .fill(t.well)
            .border(1.0, t.hair)
            .child(icons::svg(&icons::CLOCK, 13.0, t.brand).a11y_hidden())
            .child(
                text(format!("{prefix}{next_part}"))
                    .font(k.ty.small)
                    .color(t.body)
                    .flow(),
            )
    };
    card = card.child(preview_el);

    if let Some(ref orig) = draft.original {
        if is_schedule_paused(orig) {
            card = card.child(
                text("Paused: stays paused after saving.")
                    .key("sched-ed-paused-note")
                    .font(k.ty.small)
                    .color(t.muted)
                    .flow(),
            );
        }
        if let Some(dev_z) = device_iana_zone()
            && !orig.zone.is_empty()
            && orig.zone != dev_z
        {
            card = card.child(
                text(format!(
                    "Set in {}. Changing the time uses {}.",
                    orig.zone, dev_z
                ))
                .key("sched-ed-zone-note")
                .font(k.ty.small)
                .color(t.muted)
                .flow(),
            );
        }
    }

    if let Some(ref save_err) = draft.error {
        card = card.child(
            row()
                .key("sched-ed-server-error")
                .w_full()
                .min_w(0.0)
                .px(10.0)
                .py(7.0)
                .gap(6.0)
                .items_center()
                .radius(t.r_card)
                .fill(t.err_soft)
                .border(1.0, t.err.alpha(0.45))
                .child(icons::svg(&icons::ALERT, 13.0, t.err).a11y_hidden())
                .child(text(save_err).font(k.ty.small).color(t.err).flow()),
        );
    }

    // Delete confirm or action buttons
    if draft.confirm_delete
        && let Some(ref sid) = draft.editing_id
    {
        let sid_del = sid.clone();
        card = card.child(
            row()
                .key("sched-ed-delete-confirm")
                .w_full()
                .min_w(0.0)
                .px(10.0)
                .py(8.0)
                .gap(8.0)
                .items_center()
                .flex_wrap()
                .radius(t.r_card)
                .fill(t.err_soft)
                .border(1.0, t.err.alpha(0.45))
                .child(
                    text("Delete this schedule? It will not go out again.")
                        .font(k.ty.small_medium)
                        .color(t.err)
                        .flow(),
                )
                .child(compact_btn("sched-ed-delete-keep", "Keep", k, t, |st| {
                    st.schedules_ui.draft.confirm_delete = false;
                }))
                .child(danger_compact_icon_btn(
                    "sched-ed-delete-yes",
                    &icons::TRASH,
                    12.5,
                    "Confirm delete",
                    k,
                    t,
                    move |st| {
                        st.schedules_ui.close_editor();
                        st.dispatch(AppAction::CancelSchedule {
                            id: cid,
                            schedule_id: sid_del.clone(),
                        });
                    },
                )),
        );
    } else {
        let mut actions = row()
            .key("sched-ed-actions")
            .w_full()
            .min_w(0.0)
            .gap(8.0)
            .items_center()
            .flex_wrap();

        if let Some(ref sid) = draft.editing_id {
            let sid_pause = sid.clone();
            let currently_paused = live_item
                .or(draft.original.as_ref())
                .is_some_and(is_schedule_paused);
            actions = actions
                .child(danger_compact_icon_btn(
                    "sched-ed-delete",
                    &icons::TRASH,
                    12.5,
                    "Delete",
                    k,
                    t,
                    |st| {
                        st.schedules_ui.draft.confirm_delete = true;
                    },
                ))
                .child(compact_btn(
                    "sched-ed-pause",
                    if currently_paused { "Resume" } else { "Pause" },
                    k,
                    t,
                    move |st| {
                        st.dispatch(AppAction::PauseSchedule {
                            id: cid,
                            schedule_id: sid_pause.clone(),
                            paused: !currently_paused,
                        });
                    },
                ));
        }

        actions = actions
            .child(el().grow(1.0))
            .child(secondary_btn("sched-ed-cancel", "Cancel", k, t, |st| {
                st.schedules_ui.close_editor();
            }));

        let save_label = if draft.saving {
            "Saving…"
        } else if is_edit {
            "Save"
        } else {
            "Schedule"
        };
        let save_disabled = wrong.is_some() || draft.saving || version_changed;
        let save_body = row()
            .key("sched-ed-save")
            .min_h(38.0)
            .px(16.0)
            .py(6.0)
            .items_center()
            .radius(t.r_control)
            .fill(t.brand_fill)
            .child(
                text(save_label)
                    .font(k.ty.small_medium)
                    .color(t.brand_fill_ink),
            );
        actions = actions.child(sheet_button(
            save_body,
            save_label,
            save_disabled,
            k,
            move |st| {
                submit_structured_schedule(st, cid);
            },
        ));

        card = card.child(actions);
    }

    card
}

fn render_day_picker(days: &[bool; 7], k: &Kit, t: &PocketTokens) -> El {
    let mut day_row = row().key("sched-ed-day-buttons").gap(4.0).flex_wrap();
    for day in 0..7usize {
        let on = days[day];
        let body = row()
            .key(format!("sched-ed-day-{day}"))
            .size(38.0, 38.0)
            .center()
            .radius(t.r_row)
            .fill(if on { t.brand_soft } else { t.well })
            .border(1.0, if on { t.brand.alpha(0.55) } else { t.hair })
            .hover_fill(if on { t.brand_soft } else { k.c.hover })
            .child(
                text(DAY_LETTERS[day])
                    .font(k.ty.small_medium)
                    .color(if on { t.brand } else { t.muted })
                    .a11y_hidden(),
            );
        day_row = day_row.child(sheet_toggle(body, DAY_NAMES[day], None, on, k, move |st| {
            st.schedules_ui.draft.days[day] = !st.schedules_ui.draft.days[day];
        }));
    }

    let presets = row()
        .key("sched-ed-day-presets")
        .gap(6.0)
        .flex_wrap()
        .child(choice_pill(
            "sched-ed-preset-everyday",
            "Every day",
            *days == EVERY_DAY,
            k,
            t,
            |st| st.schedules_ui.draft.days = EVERY_DAY,
        ))
        .child(choice_pill(
            "sched-ed-preset-weekdays",
            "Weekdays",
            *days == WEEKDAYS,
            k,
            t,
            |st| st.schedules_ui.draft.days = WEEKDAYS,
        ))
        .child(choice_pill(
            "sched-ed-preset-weekends",
            "Weekends",
            *days == WEEKENDS,
            k,
            t,
            |st| st.schedules_ui.draft.days = WEEKENDS,
        ));

    col()
        .key("sched-ed-day-picker")
        .w_full()
        .min_w(0.0)
        .gap(6.0)
        .child(day_row)
        .child(presets)
}

fn apply_quick_once_offset(st: &mut DesktopState, delta_ms: u64) {
    let now = current_now_ms(st);
    let tz = active_tz(st);
    let dt = local_datetime(now.saturating_add(delta_ms), &tz);
    st.schedules_ui.draft.kind = ScheduleKind::Once;
    ScheduleEditorDraft::set_text_edit(&mut st.schedules_ui.draft.date, format_date_ymd(dt));
    ScheduleEditorDraft::set_text_edit(&mut st.schedules_ui.draft.time, format_time_hm(dt));
}

fn apply_quick_tomorrow_nine(st: &mut DesktopState) {
    let now = current_now_ms(st);
    let tz = active_tz(st);
    let today = local_datetime(now, &tz);
    let tomorrow_days = days_from_civil(today.year, today.month, today.day) + 1;
    let (y, m, d) = civil_from_days(tomorrow_days);
    st.schedules_ui.draft.kind = ScheduleKind::Once;
    ScheduleEditorDraft::set_text_edit(
        &mut st.schedules_ui.draft.date,
        format!("{y:04}-{m:02}-{d:02}"),
    );
    ScheduleEditorDraft::set_text_edit(&mut st.schedules_ui.draft.time, "09:00".to_string());
}

fn submit_quick_schedule(st: &mut DesktopState, cid: ConversationId) {
    let when = st.schedule_when_edit.text.trim().to_string();
    if when.is_empty() {
        return;
    }
    let compact_before = st.schedule_compact_before;
    st.schedule_when_edit.clear();

    let zone = device_iana_zone();
    if st.app.demo_mode || st.cmd_tx.is_none() {
        let now = current_now_ms(st);
        let item = ScheduleItem {
            id: format!("sched-{}", now % 100_000),
            text: when,
            next: now + 3_600_000,
            repeat: None,
            every: None,
            zone: zone.unwrap_or_else(|| "UTC".to_string()),
            runs: 0,
            paused: None,
            compact_before: compact_before.then_some(true),
            version: Some("1".to_string()),
            by: None,
            paused_by: None,
            held: None,
            skipped: None,
            skipped_at: None,
            created_at: Some(now),
        };
        let room = st.app.rooms.entry(cid).or_default();
        room.schedules.push(item);
        room.schedules.sort_by_key(|s| s.next);
        return;
    }

    st.send_command(BackendCommand::AddSchedule {
        conv_id: cid,
        schedule: NewSchedule {
            when: Some(when),
            zone,
            compact_before: compact_before.then_some(true),
            ..NewSchedule::default()
        },
    });
}

fn submit_structured_schedule(st: &mut DesktopState, cid: ConversationId) {
    let now_ms = current_now_ms(st);
    let tz = active_tz(st);
    let shortest_minutes = st
        .app
        .server_meta
        .extra
        .get("scheduleRepeatMinutes")
        .and_then(|v| v.as_u64())
        .and_then(|n| u32::try_from(n).ok())
        .filter(|&n| n >= 1)
        .unwrap_or(1);

    let timing = compute_timing(&st.schedules_ui.draft, now_ms, &tz);
    if let Some(err) = validate_draft(&st.schedules_ui.draft, &timing, now_ms, shortest_minutes) {
        st.schedules_ui.draft.error = Some(err);
        return;
    }

    let text_trimmed = st.schedules_ui.draft.text.text.trim().to_string();
    let compact_before =
        st.schedules_ui.draft.kind != ScheduleKind::Once && st.schedules_ui.draft.compact_before;
    let editing_id = st.schedules_ui.draft.editing_id.clone();
    let version = st
        .schedules_ui
        .draft
        .original
        .as_ref()
        .and_then(|o| o.version.clone());

    if st.app.demo_mode || st.cmd_tx.is_none() {
        let next_ms = timing.next_preview_ms.unwrap_or(now_ms + 3_600_000);
        let every_val = timing
            .send_every
            .as_ref()
            .and_then(|e| serde_json::to_value(e).ok());
        let id = editing_id.unwrap_or_else(|| format!("sched-{}", now_ms % 100_000));
        let item = ScheduleItem {
            id: id.clone(),
            text: text_trimmed,
            next: next_ms,
            repeat: None,
            every: every_val,
            zone: timing
                .send_zone
                .or_else(|| st.schedules_ui.draft.original.as_ref().map(|o| o.zone.clone()))
                .unwrap_or_else(|| "UTC".to_string()),
            runs: st
                .schedules_ui
                .draft
                .original
                .as_ref()
                .map_or(0, |o| o.runs),
            paused: st
                .schedules_ui
                .draft
                .original
                .as_ref()
                .and_then(|o| o.paused.clone()),
            compact_before: compact_before.then_some(true),
            version,
            by: None,
            paused_by: None,
            held: None,
            skipped: None,
            skipped_at: None,
            created_at: Some(now_ms),
        };
        let room = st.app.rooms.entry(cid).or_default();
        if let Some(existing) = room.schedules.iter_mut().find(|s| s.id == id) {
            *existing = item;
        } else {
            room.schedules.push(item);
        }
        room.schedules.sort_by_key(|s| s.next);
        st.schedules_ui.close_editor();
        return;
    }

    st.schedules_ui.draft.saving = true;
    st.schedules_ui.draft.error = None;

    if let Some(schedule_id) = editing_id {
        let change = ScheduleChange {
            text: text_trimmed,
            next: timing.send_next,
            every: timing.send_every,
            zone: timing.send_zone,
            version,
            compact_before: Some(compact_before),
        };
        st.send_command(BackendCommand::UpdateSchedule {
            conv_id: cid,
            schedule_id,
            change,
        });
    } else {
        let schedule = NewSchedule {
            when: None,
            text: Some(text_trimmed),
            next: timing.send_next,
            every: timing.send_every,
            zone: timing.send_zone.or_else(device_iana_zone),
            compact_before: Some(compact_before),
        };
        st.send_command(BackendCommand::AddSchedule {
            conv_id: cid,
            schedule,
        });
    }
}

#[allow(clippy::too_many_arguments)]
fn render_schedule_row(
    cid: ConversationId,
    idx: usize,
    item: &ScheduleItem,
    now_ms: u64,
    tz: &TzData,
    confirming_cancel: bool,
    is_being_edited: bool,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let is_paused = is_schedule_paused(item);
    let held_reason = (!is_paused)
        .then_some(item.held.as_deref())
        .flatten()
        .filter(|h| !h.is_empty());

    let item_for_edit = item.clone();
    let sid_pause = item.id.clone();
    let sid_cancel = item.id.clone();

    let edit_btn = compact_icon_btn(
        format!("sched-edit-{idx}-{}", item.id),
        &icons::EDIT,
        12.5,
        "Edit",
        k,
        t,
        move |st| {
            let now = current_now_ms(st);
            let tz = active_tz(st);
            st.schedules_ui.confirm_cancel = None;
            st.schedules_ui.draft =
                ScheduleEditorDraft::from_schedule(cid, &item_for_edit, now, &tz);
            st.schedules_ui.editor_open = true;
        },
    );

    let pause_btn = compact_btn(
        format!("sched-pause-{idx}-{}", item.id),
        if is_paused { "Resume" } else { "Pause" },
        k,
        t,
        move |st| {
            st.dispatch(AppAction::PauseSchedule {
                id: cid,
                schedule_id: sid_pause.clone(),
                paused: !is_paused,
            });
        },
    );

    let cancel_btn = danger_compact_icon_btn(
        format!("sched-cancel-{idx}-{}", item.id),
        &icons::TRASH,
        12.5,
        "Cancel",
        k,
        t,
        move |st| {
            st.schedules_ui.confirm_cancel = Some((cid, sid_cancel.clone()));
        },
    );

    let mut badges = row()
        .key(format!("sched-badges-{idx}-{}", item.id))
        .w_full()
        .min_w(0.0)
        .gap(6.0)
        .flex_wrap()
        .items_center();

    if is_paused {
        badges = badges.child(badge_pill("Paused", t.warn, t.warn_soft, k, t));
    } else if held_reason.is_some() {
        badges = badges.child(badge_pill_icon(
            &icons::SHIELD,
            11.5,
            "Held",
            t.warn,
            t.warn_soft,
            k,
            t,
        ));
    } else {
        badges = badges.child(badge_pill_icon(
            &icons::CHECK,
            11.5,
            "Active",
            t.ok,
            t.ok_soft,
            k,
            t,
        ));
    }

    if item.next > 0 {
        let next_label = format_next_run(item.next, now_ms, tz);
        let next_text = if is_paused || held_reason.is_some() {
            next_label
        } else {
            format!("{next_label} ({})", format_countdown(item.next, now_ms))
        };
        badges = badges.child(
            el().key(format!("sched-next-{idx}-{}", item.id))
                .fluid()
                .child(badge_pill_icon(
                    &icons::CLOCK,
                    11.5,
                    &next_text,
                    t.text,
                    t.well,
                    k,
                    t,
                )),
        );
    }

    if let Some(ref rep) = item.repeat
        && !rep.is_empty()
    {
        badges = badges.child(badge_pill(rep, t.link, t.card_raised, k, t));
    }
    if !item.zone.is_empty() {
        badges = badges.child(badge_pill(&item.zone, t.muted, t.card_raised, k, t));
    }
    badges = badges.child(badge_pill(
        &format!("{} runs", item.runs),
        t.muted,
        t.card_raised,
        k,
        t,
    ));
    if item.compact_before == Some(true) {
        badges = badges.child(badge_pill("compact", t.brand, t.brand_soft, k, t));
    }

    let border_color: Color = if is_being_edited {
        t.brand.alpha(0.55)
    } else {
        t.hair_strong
    };

    let mut card = col()
        .key(format!("sched-card-{idx}-{}", item.id))
        .w_full()
        .min_w(0.0)
        .padding(16.0)
        .gap(12.0)
        .radius(k.ext::<pp_design::DesignTokens>().radius.card)
        .fill(t.card)
        .border(1.0, border_color)
        .child(
            row()
                .key(format!("sched-top-{idx}-{}", item.id))
                .w_full()
                .min_w(0.0)
                .gap(8.0)
                .items_start()
                .child(
                    col()
                        .grow(1.0)
                        .min_w(0.0)
                        .child(text(&item.text).font(k.ty.ui_medium).color(t.text).flow()),
                )
                .child(
                    row()
                        .key(format!("sched-row-actions-{idx}-{}", item.id))
                        .gap(6.0)
                        .items_center()
                        .child(edit_btn)
                        .child(pause_btn)
                        .child(cancel_btn),
                ),
        )
        .child(badges);

    if let Some(reason) = held_reason {
        card = card.child(
            text(format!(
                "Held: {reason}. Cancelled at run time unless cleared."
            ))
            .key(format!("sched-held-{idx}-{}", item.id))
            .font(k.ty.small)
            .color(t.warn)
            .flow(),
        );
    }

    if let Some(skipped) = item.skipped
        && skipped > 0
    {
        let times = if skipped == 1 {
            "once".to_string()
        } else {
            format!("{skipped} times")
        };
        card = card.child(
            text(format!(
                "Skipped {times}: its last message still waits in the queue."
            ))
            .key(format!("sched-skipped-{idx}-{}", item.id))
            .font(k.ty.small)
            .color(t.muted)
            .flow(),
        );
    }

    if confirming_cancel {
        let sid_yes = item.id.clone();
        card = card.child(
            row()
                .key(format!("sched-confirm-cancel-{idx}-{}", item.id))
                .w_full()
                .min_w(0.0)
                .px(10.0)
                .py(8.0)
                .gap(8.0)
                .items_center()
                .flex_wrap()
                .radius(t.r_card)
                .fill(t.err_soft)
                .border(1.0, t.err.alpha(0.45))
                .child(
                    text("Cancel this schedule? It will not go out again.")
                        .font(k.ty.small_medium)
                        .color(t.err)
                        .flow(),
                )
                .child(compact_btn(
                    format!("sched-cancel-keep-{idx}-{}", item.id),
                    "Keep",
                    k,
                    t,
                    |st| {
                        st.schedules_ui.confirm_cancel = None;
                    },
                ))
                .child(danger_compact_icon_btn(
                    format!("sched-cancel-confirm-{idx}-{}", item.id),
                    &icons::TRASH,
                    12.5,
                    "Confirm cancel",
                    k,
                    t,
                    move |st| {
                        st.schedules_ui.confirm_cancel = None;
                        if st.schedules_ui.is_editing_conv(cid)
                            && st.schedules_ui.draft.editing_id.as_deref() == Some(sid_yes.as_str())
                        {
                            st.schedules_ui.close_editor();
                        }
                        st.dispatch(AppAction::CancelSchedule {
                            id: cid,
                            schedule_id: sid_yes.clone(),
                        });
                    },
                )),
        );
    }

    card
}

#[cfg(test)]
mod b227b_tests {
    use pp_protocol::types::{RepeatWindow, ScheduleItem, ScheduleRepeat};
    use pp_state::{ActiveModal, AppAction};
    use rune::{Env, Runtime};
    use serde_json::{Value, json};
    use tokio::sync::mpsc;

    use super::*;
    use crate::app_state::DesktopState;
    use crate::text_flow::check::{assert_no_horizontal_overflow, rect_of};
    use crate::worker::BackendCommand;
    use crate::worker::cmd_schedules::{TzData, zoned_to_unix_ms};

    const VIEW: (f32, f32) = (1280.0, 800.0);

    fn run(st: DesktopState, viewport: (f32, f32)) -> Runtime<DesktopState> {
        let mut rt = Runtime::new(st, crate::ui::render_root, viewport, Env::new(true, 1.0));
        for step in 0..4 {
            rt.frame(step as f64 * 0.5);
        }
        rt
    }

    fn settle(rt: &mut Runtime<DesktopState>, from: f64) {
        for step in 1..=4 {
            rt.frame(from + step as f64 * 0.25);
        }
    }

    fn click_key(rt: &mut Runtime<DesktopState>, key: &str, clock: f64) {
        let r = rect_of(rt, key);
        assert!(r[2] > 0.0 && r[3] > 0.0, "`{key}` must have non-zero rect: {r:?}");
        rt.click(key);
        settle(rt, clock);
    }

    fn find_el(rt: &Runtime<DesktopState>, key: &str) -> rune::ElementInfo {
        rt.elements()
            .into_iter()
            .find(|e| !e.exiting && e.key.as_deref() == Some(key))
            .unwrap_or_else(|| panic!("expected element with key `{key}`"))
    }

    fn live_schedules_state(
        schedules: Vec<ScheduleItem>,
    ) -> (DesktopState, mpsc::UnboundedReceiver<BackendCommand>) {
        let (tx, rx) = mpsc::unbounded_channel();
        let mut st = DesktopState::new_with_demo(Some(tx), None, true);
        st.apply_scene("chat");
        st.app.demo_mode = false;
        let tz = TzData::from_fixed_offset(-6 * 3600);
        // 2026-12-17 10:00 local (UTC-6).
        let now_ms = zoned_to_unix_ms(2026, 12, 17, 10, 0, &tz).expect("now");
        st.schedules_ui.test_now_ms = Some(now_ms);
        st.schedules_ui.test_tz = Some(tz);
        let room = st.app.rooms.get_mut(&101).expect("demo room 101");
        room.schedules = schedules;
        st.app.active_modal = Some(ActiveModal::Schedules);
        (st, rx)
    }

    fn sample_schedule(id: &str, next: u64, every: Option<Value>) -> ScheduleItem {
        ScheduleItem {
            id: id.to_string(),
            text: "Check the deploy status".to_string(),
            next,
            repeat: Some("weekdays at 09:00".to_string()),
            every,
            zone: "America/Chicago".to_string(),
            runs: 3,
            paused: None,
            compact_before: Some(true),
            version: Some("7".to_string()),
            by: None,
            paused_by: None,
            held: None,
            skipped: None,
            skipped_at: None,
            created_at: None,
        }
    }

    #[test]
    fn schedules_keep_quick_add_roomy_above_a_long_list() {
        for size in [(860.0, 560.0), (1440.0, 900.0)] {
            let items = (0..12)
                .map(|i| sample_schedule(&format!("s{i}"), 1_800_000_000_000, None))
                .collect();
            let (st, _rx) = live_schedules_state(items);
            let rt = run(st, size);
            let body = rect_of(&rt, "sched-list-scroll");
            let form = rect_of(&rt, "sched-form");
            let input = rect_of(&rt, "sched-input-slot");
            let action = rect_of(&rt, "sched-create-btn");
            assert!(form[0] - body[0] >= 24.0);
            assert!(input[3] >= 38.0 && action[3] >= 38.0);
            assert!(input[0] + input[2] + 10.0 <= action[0]);
            assert!(body[1] + body[3] <= size.1);
            assert!(rt.scroll_max_f64("sched-list-scroll").unwrap().1 > 0.0);
            assert_no_horizontal_overflow(&rt, "schedules-modal-card", "Schedule quick add");
        }
    }

    #[test]
    fn b227b_p176_schedule_row_shows_next_run_in_local_time() {
        let tz = TzData::from_fixed_offset(-6 * 3600);
        let next_today = zoned_to_unix_ms(2026, 12, 17, 14, 0, &tz).unwrap();
        let (st, _rx) = live_schedules_state(vec![sample_schedule("s1", next_today, None)]);
        let rt = run(st, VIEW);

        let texts: Vec<String> = rt
            .elements()
            .into_iter()
            .filter(|e| !e.exiting)
            .filter_map(|e| e.text)
            .collect();
        assert!(
            texts.iter().any(|t| t.starts_with("next: today 14:00")),
            "expected a schedule row showing local next run (`next: today 14:00`), got: {texts:?}"
        );
        assert_no_horizontal_overflow(
            &rt,
            "schedules-modal-card",
            "schedules sheet with next run",
        );
    }

    #[test]
    fn b227b_p177_quick_add_dispatches_add_schedule_with_zone() {
        let (mut st, mut rx) = live_schedules_state(Vec::new());
        st.schedule_when_edit.insert("in 2h check the deploy");
        st.schedule_compact_before = true;
        let mut rt = run(st, VIEW);
        while rx.try_recv().is_ok() {}

        click_key(&mut rt, "sched-create-btn", 2.0);

        let mut cmds = Vec::new();
        while let Ok(c) = rx.try_recv() {
            cmds.push(c);
        }
        assert!(
            cmds.iter().any(|c| matches!(
                c,
                BackendCommand::AddSchedule {
                    conv_id: 101,
                    schedule: NewSchedule {
                        when: Some(w),
                        compact_before: Some(true),
                        ..
                    }
                } if w == "in 2h check the deploy"
            )),
            "expected BackendCommand::AddSchedule for quick add, got: {cmds:?}"
        );
        // On Unix with /etc/localtime -> zoneinfo, zone must be populated.
        if let Some(expected_zone) = device_iana_zone() {
            assert!(
                cmds.iter().any(|c| matches!(
                    c,
                    BackendCommand::AddSchedule { schedule, .. }
                        if schedule.zone.as_deref() == Some(expected_zone.as_str())
                )),
                "expected zone={expected_zone:?} on quick add, got: {cmds:?}"
            );
        }
    }

    #[test]
    fn b227b_p178_p179_structured_editor_edit_and_new_dispatch_update_and_add() {
        let tz = TzData::from_fixed_offset(-6 * 3600);
        let next_today = zoned_to_unix_ms(2026, 12, 17, 14, 0, &tz).unwrap();
        let every = json!({
            "minutes": 30,
            "window": { "from": "09:00", "to": "17:00", "days": [1, 2, 3, 4, 5] }
        });
        let (st, mut rx) = live_schedules_state(vec![sample_schedule("s1", next_today, Some(every))]);
        let mut rt = run(st, VIEW);
        while rx.try_recv().is_ok() {}

        // Click Edit on row 0 -> structured editor opens prefilled from the schedule.
        click_key(&mut rt, "sched-edit-0-s1", 2.0);
        assert!(rt.state.schedules_ui.editor_open);
        assert_eq!(rt.state.schedules_ui.draft.kind, ScheduleKind::Interval);
        assert_eq!(rt.state.schedules_ui.draft.amount.text, "30");
        assert_eq!(rt.state.schedules_ui.draft.unit, RepeatUnit::Minutes);
        assert!(rt.state.schedules_ui.draft.window_on);
        assert_eq!(rt.state.schedules_ui.draft.window_from.text, "09:00");
        assert_eq!(rt.state.schedules_ui.draft.window_to.text, "17:00");
        assert_eq!(rt.state.schedules_ui.draft.days, WEEKDAYS);
        assert!(rt.state.schedules_ui.draft.compact_before);
        assert_no_horizontal_overflow(
            &rt,
            "schedules-modal-card",
            "schedules edit interval with window",
        );

        // Change text, toggle compact_before off, change unit to Hours and amount to 2, toggle Saturday on.
        rt.update(|st, _| {
            let d = &mut st.schedules_ui.draft;
            ScheduleEditorDraft::set_text_edit(&mut d.text, "Updated deploy check".to_string());
            ScheduleEditorDraft::set_text_edit(&mut d.amount, "2".to_string());
        });
        settle(&mut rt, 3.5);
        click_key(&mut rt, "sched-ed-unit-hours", 4.5);
        click_key(&mut rt, "sched-ed-day-6", 5.5);
        click_key(&mut rt, "sched-ed-compact-toggle", 6.5);
        click_key(&mut rt, "sched-ed-save", 7.5);

        let mut cmds = Vec::new();
        while let Ok(c) = rx.try_recv() {
            cmds.push(c);
        }
        assert!(
            cmds.iter().any(|c| matches!(
                c,
                BackendCommand::UpdateSchedule {
                    conv_id: 101,
                    schedule_id,
                    change,
                } if schedule_id == "s1"
                    && change.text == "Updated deploy check"
                    && change.version.as_deref() == Some("7")
                    && change.compact_before == Some(false)
                    && change.every == Some(ScheduleRepeat::Every {
                        minutes: 120,
                        window: Some(RepeatWindow {
                            from: "09:00".into(),
                            to: "17:00".into(),
                            days: Some(vec![1, 2, 3, 4, 5, 6]),
                        }),
                    })
            )),
            "expected UpdateSchedule PUT with changed interval/window/days/version, got: {cmds:?}"
        );

        // Close editor and test New Schedule -> "On days" structured creation.
        click_key(&mut rt, "sched-ed-cancel", 8.5);
        assert!(!rt.state.schedules_ui.editor_open);

        click_key(&mut rt, "sched-new-btn", 9.5);
        assert!(rt.state.schedules_ui.editor_open);
        click_key(&mut rt, "sched-ed-kind-days", 10.5);
        click_key(&mut rt, "sched-ed-preset-weekends", 11.5);
        rt.update(|st, _| {
            let d = &mut st.schedules_ui.draft;
            ScheduleEditorDraft::set_text_edit(&mut d.text, "Weekend backup".to_string());
            ScheduleEditorDraft::set_text_edit(&mut d.at, "08:30".to_string());
        });
        settle(&mut rt, 12.5);
        assert_no_horizontal_overflow(
            &rt,
            "schedules-modal-card",
            "schedules new on-days editor",
        );
        click_key(&mut rt, "sched-ed-save", 13.5);

        let mut add_cmds = Vec::new();
        while let Ok(c) = rx.try_recv() {
            add_cmds.push(c);
        }
        assert!(
            add_cmds.iter().any(|c| matches!(
                c,
                BackendCommand::AddSchedule {
                    conv_id: 101,
                    schedule,
                } if schedule.text.as_deref() == Some("Weekend backup")
                    && schedule.every == Some(ScheduleRepeat::At {
                        at: "08:30".into(),
                        days: Some(vec![0, 6]),
                    })
            )),
            "expected structured AddSchedule for On days, got: {add_cmds:?}"
        );
    }

    #[test]
    fn b227b_x09_cancel_shows_confirm_before_dispatching() {
        let tz = TzData::from_fixed_offset(-6 * 3600);
        let next_today = zoned_to_unix_ms(2026, 12, 17, 14, 0, &tz).unwrap();
        let (st, mut rx) = live_schedules_state(vec![sample_schedule("s1", next_today, None)]);
        let mut rt = run(st, VIEW);
        while rx.try_recv().is_ok() {}

        // First press on Cancel must NOT dispatch CancelSchedule; it must show the confirmation bar.
        click_key(&mut rt, "sched-cancel-0-s1", 2.0);
        let mut cmds = Vec::new();
        while let Ok(c) = rx.try_recv() {
            cmds.push(c);
        }
        assert!(
            !cmds
                .iter()
                .any(|c| matches!(c, BackendCommand::App(AppAction::CancelSchedule { .. }))),
            "first Cancel click must NOT dispatch CancelSchedule: {cmds:?}"
        );
        assert!(
            rt.elements()
                .iter()
                .any(|e| !e.exiting && e.key.as_deref() == Some("sched-confirm-cancel-0-s1")),
            "expected inline cancel confirmation bar"
        );

        // Clicking Keep dismisses the confirm without cancelling.
        click_key(&mut rt, "sched-cancel-keep-0-s1", 3.0);
        assert!(rx.try_recv().is_err(), "Keep must not dispatch CancelSchedule");
        assert!(
            !rt.elements()
                .iter()
                .any(|e| !e.exiting && e.key.as_deref() == Some("sched-confirm-cancel-0-s1")),
            "confirm bar should close after Keep"
        );

        // Cancel -> Confirm cancel dispatches AppAction::CancelSchedule.
        click_key(&mut rt, "sched-cancel-0-s1", 4.0);
        click_key(&mut rt, "sched-cancel-confirm-0-s1", 5.0);
        let mut confirm_cmds = Vec::new();
        while let Ok(c) = rx.try_recv() {
            confirm_cmds.push(c);
        }
        assert!(
            confirm_cmds.iter().any(|c| matches!(
                c,
                BackendCommand::App(AppAction::CancelSchedule {
                    id: 101,
                    schedule_id,
                }) if schedule_id == "s1"
            )),
            "expected CancelSchedule after confirming, got: {confirm_cmds:?}"
        );
    }

    #[test]
    fn b227b_t46_schedules_buttons_have_role_name_focus_and_no_overflow_at_narrow_width() {
        let tz = TzData::from_fixed_offset(-6 * 3600);
        let next_today = zoned_to_unix_ms(2026, 12, 17, 14, 0, &tz).unwrap();
        let mut long_item = sample_schedule("s1", next_today, None);
        long_item.text = "Check /home/user/Development/a-very-long-unbreakable-path-segment-that-must-wrap-cleanly-inside-the-schedule-card/deploy.sh".into();
        long_item.held = Some("spend limit reached for /a/very/long/unbreakable/session/identifier".into());

        let (st, _rx) = live_schedules_state(vec![long_item]);
        let mut rt = run(st, (900.0, 700.0));
        assert_no_horizontal_overflow(
            &rt,
            "schedules-modal-card",
            "schedules list at 900x700 with long text",
        );

        for (key, expected_name) in [
            ("schedules-close", "Close"),
            ("sched-new-btn", "New schedule"),
            ("sched-compact-toggle", "Compact before each run"),
            ("sched-edit-0-s1", "Edit"),
            ("sched-pause-0-s1", "Pause"),
            ("sched-cancel-0-s1", "Cancel"),
        ] {
            let el = find_el(&rt, key);
            assert_eq!(el.role, "button", "`{key}` must expose role=\"button\"");
            assert!(el.focusable, "`{key}` must be focusable");
            let name = el
                .accessible_name
                .clone()
                .or(el.label.clone())
                .unwrap_or_default();
            assert_eq!(name, expected_name, "`{key}` accessible name");
        }

        // Also check structured editor buttons and narrow layout.
        click_key(&mut rt, "sched-edit-0-s1", 2.0);
        click_key(&mut rt, "sched-ed-kind-interval", 3.0);
        click_key(&mut rt, "sched-ed-window-toggle", 4.0);
        assert_no_horizontal_overflow(
            &rt,
            "schedules-modal-card",
            "schedules structured editor at 900x700",
        );

        for (key, expected_name) in [
            ("sched-ed-kind-once", "Once"),
            ("sched-ed-kind-days", "On days"),
            ("sched-ed-kind-interval", "Every…"),
            ("sched-ed-window-toggle", "Only between"),
            ("sched-ed-day-1", "Monday"),
            ("sched-ed-preset-weekdays", "Weekdays"),
            ("sched-ed-compact-toggle", "Compact before each run"),
            ("sched-ed-cancel", "Cancel"),
            ("sched-ed-save", "Save"),
        ] {
            let el = find_el(&rt, key);
            assert_eq!(el.role, "button", "`{key}` must expose role=\"button\"");
            assert!(el.focusable, "`{key}` must be focusable");
            let name = el
                .accessible_name
                .clone()
                .or(el.label.clone())
                .unwrap_or_default();
            assert_eq!(name, expected_name, "`{key}` accessible name");
        }
    }

    #[test]
    fn b227b_p178_once_quick_chips_and_saved_event_lifecycle() {
        let tz = TzData::from_fixed_offset(-6 * 3600);
        let (st, mut rx) = live_schedules_state(Vec::new());
        let mut rt = run(st, VIEW);
        while rx.try_recv().is_ok() {}

        click_key(&mut rt, "sched-new-btn", 2.0);
        click_key(&mut rt, "sched-ed-quick-tomorrow9", 3.0);
        assert_eq!(rt.state.schedules_ui.draft.date.text, "2026-12-18");
        assert_eq!(rt.state.schedules_ui.draft.time.text, "09:00");

        rt.update(|st, _| {
            ScheduleEditorDraft::set_text_edit(
                &mut st.schedules_ui.draft.text,
                "Morning standup check".to_string(),
            );
        });
        settle(&mut rt, 4.0);
        click_key(&mut rt, "sched-ed-save", 5.0);

        let expected_next = zoned_to_unix_ms(2026, 12, 18, 9, 0, &tz).unwrap();
        let mut cmds = Vec::new();
        while let Ok(c) = rx.try_recv() {
            cmds.push(c);
        }
        assert!(
            cmds.iter().any(|c| matches!(
                c,
                BackendCommand::AddSchedule {
                    conv_id: 101,
                    schedule,
                } if schedule.text.as_deref() == Some("Morning standup check")
                    && schedule.next == Some(expected_next)
                    && schedule.every.is_none()
            )),
            "expected structured Once AddSchedule for tomorrow 09:00, got: {cmds:?}"
        );
        assert!(rt.state.schedules_ui.draft.saving);

        // Save failure keeps editor open and shows error.
        rt.update(|st, _| {
            st.apply_backend_event(crate::worker::BackendEvent::ScheduleSaveFailed {
                conv_id: 101,
                error: "That time has passed.".to_string(),
            });
        });
        settle(&mut rt, 6.0);
        assert!(rt.state.schedules_ui.editor_open);
        assert!(!rt.state.schedules_ui.draft.saving);
        assert_eq!(
            rt.state.schedules_ui.draft.error.as_deref(),
            Some("That time has passed.")
        );

        // Save success closes editor and upserts schedule into room.schedules.
        let saved = sample_schedule("s-new", expected_next, None);
        rt.update(|st, _| {
            st.apply_backend_event(crate::worker::BackendEvent::ScheduleSaved {
                conv_id: 101,
                item: saved,
            });
        });
        settle(&mut rt, 7.0);
        assert!(!rt.state.schedules_ui.editor_open);
        assert!(
            rt.state
                .app
                .rooms
                .get(&101)
                .unwrap()
                .schedules
                .iter()
                .any(|s| s.id == "s-new")
        );
    }
}
