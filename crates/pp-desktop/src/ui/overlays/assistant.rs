//! Native Voice Assistant mode overlay (`web/assistant-mode.js` + `web/assistant-line.js` parity).
//!
//! Full-window "Line" voice surface rendered above the workspace when `s.assistant.is_open()`:
//! - Live Hush dictation words (`settled` + muted `interim`).
//! - Native voice waveform bar driven by live mic levels (listening) and Pippen PCM RMS levels
//!   (speaking), respecting reduced motion.
//! - Streaming Markdown reply from `POST /api/pip/ask` + `GET /api/pip/turns/:turn` with
//!   clickable `/s/ID` linked-session navigation and approval handoff ("Review in PiP").
//! - Tap-or-hold circular mic control (quick tap < 250 ms latches hands-free listening; hold
//!   >= 250 ms sends on release; drag > 72 pt cancels) plus immediate "Stop" button while speaking.

use std::time::{Duration, Instant};

use rune::{Anim, Color, Cursor, Curve, El, Icon, ScrollSpec, TextStyle, col, el, row, text};
use rune_kit::Kit;

use crate::app_state::{AssistantPhase, DesktopState, HoldSource};
use crate::assistant_shortcut::{host_key_platform, shortcut_text};
use crate::text_flow::TextFlow;
use crate::theme_kit::{PocketScrollBar, PocketTokens};
use crate::ui::markdown::reply_md;
use crate::ui::sheets_extensions::open_pocket_models_sheet;
use crate::ui::sheets_settings::widgets::{badge_pill, sheet_button};
use crate::ui::working_mark::{WorkingKind, working_mark};
use crate::ui::{icons, motion};

const TOUCH_HOLD_MS: u64 = 250;

static MIC_ICON: Icon = Icon {
    name: "mic",
    view: 24.0,
    body: r#"<path d="M12 2a3 3 0 00-3 3v7a3 3 0 006 0V5a3 3 0 00-3-3z M19 10v2a7 7 0 01-14 0v-2 M12 19v3" fill="none" stroke="currentColor" stroke-width="1.85" stroke-linecap="round" stroke-linejoin="round"/>"#,
};

const QUESTION_STYLE: TextStyle = TextStyle::new(22.0, 560.0).lh(30.0);

fn is_owner(s: &DesktopState) -> bool {
    s.app.user.role.eq_ignore_ascii_case("owner")
}

fn no_hush_message(s: &DesktopState) -> &'static str {
    if is_owner(s) {
        "Set up local dictation in Pocket Models to use Assistant mode."
    } else {
        "Ask the owner to set up local dictation in Pocket Models."
    }
}

fn hint_text(s: &DesktopState) -> String {
    let platform = host_key_platform();
    let sc = shortcut_text(&s.resolved_assistant_shortcut(platform), platform);
    match s.assistant.phase {
        AssistantPhase::Listening => {
            if s.assistant.hold_source == Some(HoldSource::Tap) {
                "Tap to send".to_string()
            } else {
                "Release to send".to_string()
            }
        }
        AssistantPhase::Transcribing => "Sending to PiP".to_string(),
        AssistantPhase::Thinking => "Esc closes".to_string(),
        AssistantPhase::Speaking => "Tap or hold to interrupt · Stop silences".to_string(),
        AssistantPhase::Ready => format!("Tap or hold the mic · hold {sc}"),
        AssistantPhase::Error | AssistantPhase::Done => {
            format!("Hold {sc} or tap the mic · Esc closes")
        }
        AssistantPhase::NoHush | AssistantPhase::Closed => String::new(),
    }
}

fn render_voice_line(s: &DesktopState, k: &Kit, t: &PocketTokens) -> El {
    let reduced = motion::is_reduced(s);
    let ease = if reduced {
        Anim::INSTANT
    } else {
        Curve::tween(0.065, motion::WEB_EASE_OUT).into()
    };

    let phase = s.assistant.phase;
    let active_color = match phase {
        AssistantPhase::Listening
        | AssistantPhase::Transcribing
        | AssistantPhase::Thinking
        | AssistantPhase::Speaking => t.brand,
        AssistantPhase::Error => t.err,
        _ => t.hair_strong,
    };

    let mut bars = row()
        .key("assistant-voice-line")
        .w_full()
        .h(44.0)
        .px(16.0)
        .items_center()
        .justify_between()
        .radius(t.r_card)
        .fill(t.well)
        .border(
            1.0,
            if matches!(phase, AssistantPhase::Listening | AssistantPhase::Speaking) {
                t.brand.alpha(0.35)
            } else {
                t.hair
            },
        )
        .a11y_hidden();

    let count = s.assistant.input_waveform.0.len();
    for i in 0..count {
        let h = match phase {
            AssistantPhase::Listening => {
                if reduced {
                    let steps = usize::from(*s.assistant.input_waveform.0.last().unwrap_or(&0))
                        .div_ceil(64);
                    let lit = count * steps / 4;
                    if i < lit { 12.0 } else { 3.0 }
                } else {
                    let lvl = f32::from(s.assistant.input_waveform.0[i]) / 255.0;
                    3.0 + 27.0 * lvl
                }
            }
            AssistantPhase::Speaking => {
                let amp = s.assistant.output_level;
                if reduced {
                    let lit = ((amp * count as f32).round() as usize).min(count);
                    if i < lit { 12.0 } else { 3.0 }
                } else {
                    let center = (count as f32 - 1.0) * 0.5;
                    let dist = ((i as f32 - center) / center.max(1.0)).abs();
                    let envelope = (1.0 - dist * dist).max(0.15);
                    let ripple = 0.72 + 0.28 * ((i as f32 * 0.9 + amp * 12.0).sin().abs());
                    3.0 + 27.0 * amp * envelope * ripple
                }
            }
            AssistantPhase::Thinking | AssistantPhase::Transcribing => {
                let center = (count as f32 - 1.0) * 0.5;
                let dist = ((i as f32 - center) / center.max(1.0)).abs();
                if dist < 0.35 { 8.0 } else { 3.0 }
            }
            _ => 3.0,
        };
        bars = bars.child(
            el().size(3.5, h)
                .radius(1.75)
                .fill(active_color)
                .frame_motion(ease),
        );
    }

    let _ = k;
    bars
}

fn header_button(
    key: &str,
    label: &str,
    a11y: &str,
    k: &Kit,
    t: &PocketTokens,
    on_press: impl Fn(&mut DesktopState) + 'static,
) -> El {
    let body = row()
        .key(key)
        .min_h(32.0)
        .px(12.0)
        .py(6.0)
        .gap(6.0)
        .items_center()
        .radius(t.r_control)
        .fill(t.card)
        .border(1.0, t.hair_strong)
        .hover_fill(k.c.hover)
        .press_fill(k.c.pressed)
        .child(text(label).font(k.ty.small_medium).color(t.text));
    sheet_button(body, a11y, false, k, on_press)
}

fn action_pill(
    key: &str,
    label: &str,
    primary: bool,
    k: &Kit,
    t: &PocketTokens,
    on_press: impl Fn(&mut DesktopState) + 'static,
) -> El {
    let (fill, border, fg, hover, press) = if primary {
        (
            t.brand_fill,
            t.brand_fill,
            t.brand_fill_ink,
            t.brand_fill_hover,
            t.brand_fill_pressed,
        )
    } else {
        (t.card, t.hair_strong, t.text, k.c.hover, k.c.pressed)
    };
    let body = row()
        .key(key)
        .min_h(36.0)
        .px(16.0)
        .py(8.0)
        .gap(6.0)
        .items_center()
        .radius(t.r_control)
        .fill(fill)
        .border(1.0, border)
        .hover_fill(hover)
        .press_fill(press)
        .child(text(label).font(k.ty.ui_medium).color(fg));
    sheet_button(body, label, false, k, on_press)
}

/// Renders the full-window Voice Assistant overlay if `s.assistant.is_open()`.
pub fn render_assistant_overlay(s: &DesktopState, k: &Kit) -> Option<El> {
    if !s.assistant.is_open() {
        return None;
    }

    let t = k.ext::<PocketTokens>();
    let phase = s.assistant.phase;
    let is_listening = phase == AssistantPhase::Listening;
    let tap_listening = is_listening && s.assistant.hold_source == Some(HoldSource::Tap);
    let hold_disabled = phase == AssistantPhase::Transcribing || s.assistant.sending;
    let show_answer_area = s.assistant.show_answer_area();
    let has_answer = !s.assistant.answer.trim().is_empty();

    let (chip_fg, chip_bg) = match phase {
        AssistantPhase::Listening
        | AssistantPhase::Transcribing
        | AssistantPhase::Thinking
        | AssistantPhase::Speaking => (t.brand, t.brand_soft),
        AssistantPhase::Error => (t.err, t.err_soft),
        AssistantPhase::Done => (t.ok, t.ok_soft),
        _ => (t.muted, t.well),
    };

    // 1. Top bar: PiP + visual state pill, Play reply, Open in PiP, Close (Esc).
    let mut top_actions = row().gap(8.0).items_center().flex_wrap();
    if s.can_replay_assistant() {
        top_actions = top_actions.child(header_button(
            "assistant-replay",
            "Play reply",
            "Play reply",
            k,
            &t,
            |st| st.replay_assistant_reply(),
        ));
    }
    if show_answer_area {
        top_actions = top_actions.child(header_button(
            "assistant-open-pip",
            "Open in PiP",
            "Open in PiP",
            k,
            &t,
            |st| st.open_assistant_in_pip(),
        ));
    }
    let close_body = row()
        .key("assistant-close")
        .min_h(32.0)
        .px(10.0)
        .py(6.0)
        .gap(6.0)
        .items_center()
        .radius(t.r_control)
        .fill(t.card)
        .border(1.0, t.hair_strong)
        .hover_fill(k.c.hover)
        .press_fill(k.c.pressed)
        .child(text("Esc").font(k.ty.small.mono()).color(t.muted))
        .child(icons::svg(&icons::CLOSE, 13.0, t.muted).a11y_hidden());
    top_actions = top_actions.child(sheet_button(
        close_body,
        "Close Assistant mode",
        false,
        k,
        |st| st.close_assistant(),
    ));

    let top_bar = row()
        .key("assistant-top")
        .w_full()
        .min_w(0.0)
        .px(24.0)
        .py(16.0)
        .gap(12.0)
        .items_center()
        .justify_between()
        .border_sides([0.0, 0.0, 1.0, 0.0], t.hair)
        .child(
            row()
                .gap(10.0)
                .items_center()
                .child(text("PiP").font(k.ty.body_medium).color(t.text))
                .child(badge_pill(
                    s.assistant.visual_label(),
                    chip_fg,
                    chip_bg,
                    k,
                    &t,
                )),
        )
        .child(top_actions);

    // 2. Question display above the voice line.
    let question_el: El = match phase {
        AssistantPhase::NoHush => text("Local dictation needed")
            .key("assistant-question")
            .font(k.text(QUESTION_STYLE))
            .color(t.text)
            .flow(),
        AssistantPhase::Ready => text("Tap or hold to talk to PiP")
            .key("assistant-question")
            .font(k.text(QUESTION_STYLE))
            .color(t.muted)
            .flow(),
        AssistantPhase::Listening | AssistantPhase::Transcribing => {
            let settled = s.assistant.settled.trim();
            let interim = s.assistant.interim.trim();
            if settled.is_empty() && interim.is_empty() {
                text(if phase == AssistantPhase::Transcribing {
                    "Transcribing…"
                } else {
                    "Listening…"
                })
                .key("assistant-question")
                .font(k.text(QUESTION_STYLE))
                .color(t.muted)
                .flow()
            } else {
                let mut words = row()
                    .key("assistant-question")
                    .w_full()
                    .min_w(0.0)
                    .gap(6.0)
                    .flex_wrap();
                if !settled.is_empty() {
                    words = words.child(
                        text(settled)
                            .font(k.text(QUESTION_STYLE))
                            .color(t.text)
                            .flow(),
                    );
                }
                if !interim.is_empty() {
                    words = words.child(
                        text(interim)
                            .font(k.text(QUESTION_STYLE))
                            .color(t.muted)
                            .flow(),
                    );
                }
                words
            }
        }
        _ => text(s.assistant.prompt.as_str())
            .key("assistant-question")
            .font(k.text(QUESTION_STYLE))
            .color(t.text)
            .flow(),
    };

    // 3. Scrollable reading area below the voice line.
    let mut reading_inner = col()
        .key("assistant-reading-inner")
        .w_full()
        .min_w(0.0)
        .gap(14.0);

    match phase {
        AssistantPhase::NoHush => {
            reading_inner = reading_inner.child(
                col()
                    .key("assistant-no-hush-card")
                    .w_full()
                    .min_w(0.0)
                    .padding(18.0)
                    .gap(12.0)
                    .radius(t.r_card)
                    .fill(t.card)
                    .border(1.0, t.hair_strong)
                    .child(text(no_hush_message(s)).font(k.ty.ui).color(t.muted).flow())
                    .child(
                        row()
                            .gap(10.0)
                            .items_center()
                            .flex_wrap()
                            .child(action_pill(
                                "assistant-setup-dictation",
                                if is_owner(s) {
                                    "Set up dictation"
                                } else {
                                    "See what is set up"
                                },
                                is_owner(s),
                                k,
                                &t,
                                |st| {
                                    st.close_assistant();
                                    open_pocket_models_sheet(st);
                                },
                            )),
                    ),
            );
        }
        AssistantPhase::Error => {
            let err_msg = s
                .assistant
                .error
                .as_deref()
                .unwrap_or("Could not send to PiP.");
            let mut err_actions = row().gap(10.0).items_center().flex_wrap();
            if s.assistant.can_retry() {
                err_actions =
                    err_actions.child(action_pill("assistant-retry", "Retry", true, k, &t, |st| {
                        st.retry_assistant_send()
                    }));
            }
            err_actions = err_actions.child(action_pill(
                "assistant-error-open-pip",
                "Open in PiP",
                false,
                k,
                &t,
                |st| st.open_assistant_in_pip(),
            ));
            reading_inner = reading_inner.child(
                col()
                    .key("assistant-error-card")
                    .role("alert")
                    .w_full()
                    .min_w(0.0)
                    .padding(18.0)
                    .gap(12.0)
                    .radius(t.r_card)
                    .fill(t.err_soft)
                    .border(1.0, t.err.alpha(0.45))
                    .child(text(err_msg).font(k.ty.ui).color(t.err).flow())
                    .child(err_actions),
            );
        }
        _ if show_answer_area => {
            let live_activity = phase == AssistantPhase::Thinking
                && !s.assistant.is_answering()
                && s.assistant.approvals.is_empty();
            let activity_line = if live_activity {
                if s.assistant.activity.is_empty() {
                    "Thinking"
                } else {
                    s.assistant.activity.as_str()
                }
            } else {
                s.assistant.activity_done.as_str()
            };
            if !activity_line.is_empty() {
                let mut act_row = row()
                    .key("assistant-activity")
                    .w_full()
                    .min_w(0.0)
                    .gap(8.0)
                    .items_center();
                if live_activity {
                    act_row = act_row.child(working_mark(
                        WorkingKind::Spinner,
                        13.0,
                        t.brand,
                        "assistant-activity-spinner",
                        &t,
                    ));
                }
                act_row = act_row.child(
                    text(activity_line)
                        .font(k.ty.small)
                        .color(if live_activity { t.brand } else { t.muted })
                        .flow(),
                );
                reading_inner = reading_inner.child(act_row);
            }

            if has_answer {
                let md = reply_md(&s.assistant.answer, s, s.assistant.pip_id, k)
                    .key(format!("assistant-answer-md-{}", s.assistant.turn_id))
                    .streaming(s.assistant.streaming)
                    .selectable(true)
                    .wrap_anywhere(true)
                    .build(k);
                reading_inner = reading_inner.child(
                    col()
                        .key("assistant-answer-box")
                        .w_full()
                        .min_w(0.0)
                        .child(md),
                );
            }

            if s.assistant.aborted {
                reading_inner = reading_inner.child(
                    text("Stopped")
                        .key("assistant-stopped")
                        .font(k.ty.small)
                        .color(t.muted),
                );
            }

            if let Some(err) = s.assistant.error.as_deref() {
                reading_inner = reading_inner.child(
                    text(err)
                        .key("assistant-turn-error")
                        .font(k.ty.ui)
                        .color(t.err)
                        .flow(),
                );
            }

            if let Some(first_approval) = s.assistant.approvals.first() {
                reading_inner = reading_inner.child(
                    row()
                        .key("assistant-approval-banner")
                        .role("status")
                        .w_full()
                        .min_w(0.0)
                        .px(16.0)
                        .py(12.0)
                        .gap(10.0)
                        .items_center()
                        .justify_between()
                        .flex_wrap()
                        .radius(t.r_control)
                        .fill(t.warn_soft)
                        .border(1.0, t.warn.alpha(0.45))
                        .child(
                            row()
                                .gap(8.0)
                                .items_center()
                                .grow(1.0)
                                .min_w(0.0)
                                .child(icons::svg(&icons::SHIELD, 14.0, t.warn).a11y_hidden())
                                .child(
                                    text(format!(
                                        "PiP waits for your approval: {}",
                                        first_approval.tool
                                    ))
                                    .font(k.ty.small_medium)
                                    .color(t.text)
                                    .flow(),
                                ),
                        )
                        .child(action_pill(
                            "assistant-review-pip",
                            "Review in PiP",
                            false,
                            k,
                            &t,
                            |st| st.review_assistant_in_pip(),
                        )),
                );
            }
        }
        _ => {}
    }

    let center_col = col()
        .key("assistant-center-col")
        .w_full()
        .max_w(680.0)
        .min_w(0.0)
        .grow(1.0)
        .min_h(0.0)
        .px(24.0)
        .py(20.0)
        .gap(16.0)
        .child(question_el)
        .child(render_voice_line(s, k, &t))
        .child(
            col()
                .key("assistant-reading-scroll")
                .w_full()
                .min_w(0.0)
                .grow(1.0)
                .min_h(0.0)
                .scroll(ScrollSpec::default())
                .child(reading_inner)
                .pocket_scroll_bar(k),
        );

    let stage_body = col()
        .key("assistant-stage-body")
        .w_full()
        .min_w(0.0)
        .grow(1.0)
        .min_h(0.0)
        .items_center()
        .child(center_col);

    // 4. Footer: contextual hint + large circular Mic button + Stop button while speaking.
    let mut card = col()
        .key("assistant-stage")
        .role("dialog")
        .label("Assistant mode")
        .w_full()
        .max_w(860.0)
        .h_full()
        .max_h(680.0)
        .min_w(0.0)
        .min_h(0.0)
        .radius(t.r_card)
        .fill(t.panel)
        .border(1.0, t.hair_strong)
        .child(top_bar)
        .child(stage_body);

    if phase != AssistantPhase::NoHush {
        let hold_label = if tap_listening {
            "Tap to send"
        } else if is_listening {
            "Release to send"
        } else if phase == AssistantPhase::Speaking {
            "Tap or hold to interrupt"
        } else if show_answer_area {
            "Tap or hold to follow up"
        } else {
            "Tap or hold to talk"
        };

        let mic_fill = if is_listening {
            t.brand_fill
        } else {
            t.card_raised
        };
        let mic_border = if is_listening {
            t.brand_fill
        } else {
            t.hair_strong
        };
        let mic_fg = if is_listening {
            t.brand_fill_ink
        } else {
            t.text
        };

        let mut mic_btn = el()
            .key("assistant-hold")
            .role("button")
            .label(hold_label)
            .help(hold_label)
            .size(56.0, 56.0)
            .center()
            .radius(28.0)
            .fill(mic_fill)
            .border(1.5, mic_border)
            .child(icons::svg(&MIC_ICON, 22.0, mic_fg).a11y_hidden());

        if !hold_disabled {
            mic_btn = mic_btn
                .cursor(Cursor::Pointer)
                .hit()
                .focusable(true)
                .hover_fill(if is_listening {
                    t.brand_fill_hover
                } else {
                    k.c.hover
                })
                .press_fill(if is_listening {
                    t.brand_fill_pressed
                } else {
                    k.c.pressed
                })
                .on_pressing_change(
                    |st: &mut DesktopState, pressing: bool, _tx: &mut rune::Tx| {
                        if pressing {
                            if st.assistant.phase == AssistantPhase::Transcribing
                                || st.assistant.sending
                            {
                                return;
                            }
                            let was_listening = st.assistant.phase == AssistantPhase::Listening;
                            st.assistant.mic_press_was_listening = was_listening;
                            st.assistant.mic_press_started_at = Some(Instant::now());
                            if !was_listening {
                                st.start_assistant_hold(HoldSource::Pointer);
                            }
                        } else {
                            let Some(started_at) = st.assistant.mic_press_started_at.take() else {
                                return;
                            };
                            if st.assistant.mic_press_was_listening {
                                st.release_assistant_hold(None);
                            } else if started_at.elapsed() < Duration::from_millis(TOUCH_HOLD_MS) {
                                st.latch_assistant_hold(Some(HoldSource::Pointer));
                            } else {
                                st.release_assistant_hold(Some(HoldSource::Pointer));
                            }
                        }
                    },
                )
                .on_key(
                    |st: &mut DesktopState, ev: &rune::KeyEvent, _tx: &mut rune::Tx| {
                        let activate = matches!(ev.key, rune::Key::Enter)
                            || matches!(&ev.key, rune::Key::Text(s) if s == " ");
                        if !activate || ev.mods != rune::Mods::NONE {
                            return false;
                        }
                        if st.assistant.phase == AssistantPhase::Listening {
                            st.release_assistant_hold(None);
                        } else if st.assistant.phase != AssistantPhase::Transcribing
                            && !st.assistant.sending
                            && st.start_assistant_hold(HoldSource::Tap)
                        {
                            st.latch_assistant_hold(Some(HoldSource::Tap));
                        }
                        true
                    },
                );
        }

        let mut controls = row().gap(12.0).items_center().child(mic_btn);
        if phase == AssistantPhase::Speaking {
            let stop_body = row()
                .key("assistant-stop")
                .min_h(40.0)
                .px(16.0)
                .py(8.0)
                .gap(8.0)
                .items_center()
                .radius(t.r_pill)
                .fill(t.err_soft)
                .border(1.0, t.err.alpha(0.45))
                .hover_fill(t.err.alpha(0.22))
                .press_fill(t.err.alpha(0.32))
                .child(icons::svg(&icons::STOP, 14.0, t.err).a11y_hidden())
                .child(text("Stop").font(k.ty.ui_medium).color(t.err));
            controls = controls.child(sheet_button(stop_body, "Stop speaking", false, k, |st| {
                st.stop_assistant_speaking()
            }));
        }

        let foot = col()
            .key("assistant-foot")
            .w_full()
            .min_w(0.0)
            .px(24.0)
            .py(16.0)
            .gap(10.0)
            .items_center()
            .border_sides([1.0, 0.0, 0.0, 0.0], t.hair)
            .child(
                text(hint_text(s))
                    .key("assistant-hint")
                    .font(k.ty.small)
                    .color(t.muted)
                    .flow(),
            )
            .child(controls);

        card = card.child(foot);
    }

    card = card.on_escape(|st: &mut DesktopState, _| st.close_assistant());

    let scrim = el()
        .key("assistant-overlay")
        .absolute(0.0, 0.0)
        .w_full()
        .h_full()
        .padding(24.0)
        .center()
        .fill(Color::srgba_u8(0, 0, 0, 143))
        .hit()
        .on_press(|st: &mut DesktopState| st.close_assistant())
        .child(card.hit().on_press(|_: &mut DesktopState| {}));

    Some(scrim)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app_state::DesktopState;
    use crate::text_flow::check::assert_no_horizontal_overflow;
    use crate::worker::BackendCommand;
    use pp_protocol::types::{
        AssistantTurn, ClientBlock, ClientEntry, HushStatus, LocalModelStatus, TurnApproval,
        TurnSpeech,
    };
    use rune::{Env, Key, KeyEvent, Mods, Runtime};
    use tokio::sync::mpsc::unbounded_channel;

    fn run_overlay(st: DesktopState, viewport: (f32, f32)) -> Runtime<DesktopState> {
        let mut rt = Runtime::new(st, crate::ui::render_root, viewport, Env::new(true, 1.0));
        rt.frame(0.0);
        rt.frame(0.5);
        rt
    }

    fn has_text(rt: &Runtime<DesktopState>, needle: &str) -> bool {
        rt.a11y_json().contains(needle)
            || rt
                .elements()
                .iter()
                .any(|e| !e.exiting && e.text.as_deref().is_some_and(|t| t.contains(needle)))
    }

    fn has_key(rt: &Runtime<DesktopState>, key: &str) -> bool {
        rt.elements()
            .iter()
            .any(|e| !e.exiting && e.key.as_deref() == Some(key))
    }

    fn blocked_replay_state() -> (
        DesktopState,
        tokio::sync::mpsc::UnboundedReceiver<BackendCommand>,
    ) {
        let (tx, mut rx) = unbounded_channel::<BackendCommand>();
        let mut st = DesktopState::new_with_demo(Some(tx), None, true);
        st.apply_scene("chat");
        st.app.demo_mode = false;
        st.app.server_meta.pip = true;
        st.app.server_meta.pocket_version = Some("0.36.7".into());
        st.app.user.role = "owner".into();
        let mut hush = HushStatus::default();
        hush.model.state = "ready".into();
        st.on_hush_status_loaded(hush);
        st.on_pippen_status_loaded(LocalModelStatus {
            state: "ready".into(),
            size_mb: 38,
            ..Default::default()
        });
        st.app.assistant_speak = true;

        assert!(st.start_assistant_hold(HoldSource::Key));
        let sid = st.assistant.dictation_session_id.unwrap();
        st.release_assistant_hold(Some(HoldSource::Key));
        st.handle_assistant_dictation_result(sid, &["Deploy status?".into()], "");
        st.handle_assistant_dictation_ended(sid);
        let turn_seq = st.assistant.turn_seq;
        st.on_assistant_turn_snapshot(
            turn_seq,
            AssistantTurn {
                turn: 12,
                pip: 55,
                state: "done".into(),
                rows: vec![ClientEntry::Assistant {
                    id: 1,
                    blocks: vec![ClientBlock::Text {
                        text: "All tests pass.".into(),
                    }],
                    stop_reason: None,
                    error: None,
                    model: None,
                    provider: None,
                    at: None,
                    partial: None,
                }],
                speech: TurnSpeech {
                    ack: None,
                    rest: Some("All tests pass.".into()),
                },
                ..Default::default()
            },
        );
        let mut utterance_id = None;
        while let Ok(cmd) = rx.try_recv() {
            if let BackendCommand::AssistantSpeak {
                utterance_id: id, ..
            } = cmd
            {
                utterance_id = Some(id);
            }
        }
        let utterance_id = utterance_id.expect("PiP speech");
        st.on_assistant_speech_failed(
            turn_seq,
            utterance_id,
            "Audio output failed: device unavailable".into(),
        );
        assert!(st.can_replay_assistant());
        (st, rx)
    }

    #[test]
    fn no_hush_overlay_renders_and_opens_pocket_models() {
        let (tx, _rx) = unbounded_channel::<BackendCommand>();
        let mut st = DesktopState::new_with_demo(Some(tx), None, true);
        st.apply_scene("chat");
        st.app.server_meta.pip = true;
        st.app.user.role = "owner".into();
        st.open_assistant();
        assert_eq!(st.assistant.phase, AssistantPhase::NoHush);

        let mut rt = run_overlay(st, (1280.0, 800.0));
        assert!(has_key(&rt, "assistant-overlay"));
        assert!(has_text(&rt, "Local dictation needed"));
        assert!(has_key(&rt, "assistant-setup-dictation"));
        assert_no_horizontal_overflow(&rt, "assistant-stage", "no-hush 1280x800");

        rt.click("assistant-setup-dictation");
        rt.frame(1.0);
        assert_eq!(rt.state.assistant.phase, AssistantPhase::Closed);
        assert_eq!(rt.state.app.active_modal, Some(pp_state::ActiveModal::Hush));
    }

    #[test]
    fn speaking_overlay_shows_stop_button_answer_and_approval_banner() {
        let (tx, mut rx) = unbounded_channel::<BackendCommand>();
        let mut st = DesktopState::new_with_demo(Some(tx), None, true);
        st.apply_scene("chat");
        st.app.demo_mode = false;
        st.app.server_meta.pip = true;
        st.app.user.role = "owner".into();
        let mut hush = HushStatus::default();
        hush.model.state = "ready".into();
        st.on_hush_status_loaded(hush);
        st.on_pippen_status_loaded(LocalModelStatus {
            state: "ready".into(),
            size_mb: 38,
            ..Default::default()
        });
        st.app.assistant_speak = true;

        assert!(st.start_assistant_hold(HoldSource::Key));
        let sid = st.assistant.dictation_session_id.unwrap();
        st.release_assistant_hold(Some(HoldSource::Key));
        st.handle_assistant_dictation_result(sid, &["Deploy status?".into()], "");
        st.handle_assistant_dictation_ended(sid);
        let turn_seq = st.assistant.turn_seq;
        st.on_assistant_turn_snapshot(
            turn_seq,
            AssistantTurn {
                turn: 12,
                pip: 55,
                state: "working".into(),
                rows: vec![ClientEntry::Assistant {
                    id: 1,
                    blocks: vec![ClientBlock::Text {
                        text: "Checking [Release build](/s/101) now.".into(),
                    }],
                    stop_reason: None,
                    error: None,
                    model: None,
                    provider: None,
                    at: None,
                    partial: None,
                }],
                approvals: vec![TurnApproval {
                    id: "ap-1".into(),
                    tool: "bash".into(),
                }],
                speech: TurnSpeech {
                    ack: Some("Checking release build now.".into()),
                    rest: None,
                },
                ..Default::default()
            },
        );
        while rx.try_recv().is_ok() {}
        assert_eq!(st.assistant.phase, AssistantPhase::Speaking);

        let mut rt = run_overlay(st, (1280.0, 800.0));
        assert!(has_key(&rt, "assistant-stop"));
        assert!(has_key(&rt, "assistant-approval-banner"));
        assert!(has_text(&rt, "Deploy status?"));
        assert!(has_text(&rt, "PiP waits for your approval: bash"));
        assert_no_horizontal_overflow(&rt, "assistant-stage", "speaking 1280x800");

        rt.click("assistant-stop");
        rt.frame(1.0);
        assert_eq!(rt.state.assistant.phase, AssistantPhase::Thinking);
        assert!(!has_key(&rt, "assistant-stop"));
        let mut stopped_cmd = false;
        while let Ok(cmd) = rx.try_recv() {
            if matches!(cmd, BackendCommand::AssistantStopSpeech) {
                stopped_cmd = true;
            }
        }
        assert!(stopped_cmd, "Stop button must dispatch AssistantStopSpeech");
    }

    #[test]
    fn done_overlay_play_reply_uses_return_and_speaks_once() {
        let (st, mut rx) = blocked_replay_state();
        assert_eq!(st.assistant.phase, AssistantPhase::Done);
        let mut rt = run_overlay(st, (1280.0, 800.0));
        assert!(has_key(&rt, "assistant-replay"));
        assert!(has_text(&rt, "Play reply"));
        assert_no_horizontal_overflow(&rt, "assistant-stage", "done replay 1280x800");

        rt.update(|_, tx| tx.focus("assistant-replay", true));
        rt.frame(1.0);
        assert_eq!(rt.presented_focus_key(), Some("assistant-replay"));
        rt.key(KeyEvent {
            key: Key::Enter,
            mods: Mods::NONE,
        });
        rt.frame(1.05);
        assert_eq!(rt.state.assistant.phase, AssistantPhase::Speaking);
        assert!(!has_key(&rt, "assistant-replay"));

        let mut speaks = Vec::new();
        while let Ok(cmd) = rx.try_recv() {
            if let BackendCommand::AssistantSpeak { text, .. } = cmd {
                speaks.push(text);
            }
        }
        assert_eq!(speaks, vec!["All tests pass.".to_string()]);
    }

    #[test]
    fn play_reply_action_is_hidden_when_speech_is_disabled() {
        let (mut st, _rx) = blocked_replay_state();
        st.app.assistant_speak = false;
        assert!(!st.can_replay_assistant());
        let rt = run_overlay(st, (1280.0, 800.0));
        assert!(!has_key(&rt, "assistant-replay"));
        assert!(!has_text(&rt, "Play reply"));
    }
}
