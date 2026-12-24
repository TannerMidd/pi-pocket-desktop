//! The screens of the first-run walkthrough (web `web/onboarding-screen.js`,
//! `onboarding-features.js`): what Pi Pocket can do, a step at a time, with everything off until
//! its owner turns it on. Each choice applies as it is made. The state is in `app_state/setup.rs`.

use pp_protocol::types::ExtensionModuleRow;
use pp_state::features::FEATURES;
use pp_state::{ActiveModal, AppAction};
use rune::{Color, Cursor, El, Icon, ScrollSpec, TextStyle, col, el, row, text};
use rune_kit::{Kit, headless};

use crate::app_state::DesktopState;
use crate::app_state::setup::{
    FeatureRow, feature_rows, guard_warning, in_words, missing_needs, step_group, summary_of,
    switch_question,
};
use crate::text_flow::TextFlow;
use crate::theme_kit::{PocketScrollBar, PocketTokens};
use crate::ui::sheets_settings::widgets::{
    choice_pill, compact_btn, kit_focus_ring, sheet_button, sheet_toggle, switch_track,
};
use crate::ui::{icons, overlays, working_mark};

const PANEL: (f32, f32) = (760.0, 860.0);
const CONTENT_W: f32 = 600.0;
/// Where a row's words start: after its icon.
const INDENT: f32 = 36.0;

const HERO: TextStyle = TextStyle::new(34.0, 600.0).lh(42.0);
const TITLE: TextStyle = TextStyle::new(28.0, 600.0).lh(35.0);
const LEAD: TextStyle = TextStyle::new(15.0, 420.0).lh(23.0);
const NAME: TextStyle = TextStyle::new(15.0, 520.0).lh(21.0);
const LINE: TextStyle = TextStyle::new(13.5, 420.0).lh(20.0);

pub(crate) fn feature_icon(file: &str) -> &'static Icon {
    match FEATURES.get(file).map_or("", |text| text.icon.as_str()) {
        "archive" => &icons::ARCHIVE,
        "artifact" => &icons::ARTIFACT,
        "chat" | "reply" => &icons::CHAT,
        "check" => &icons::CHECK,
        "clock" => &icons::CLOCK,
        "command" => &icons::COMMAND,
        "download" => &icons::RELOAD,
        "eye" => &icons::EYE,
        "fork" => &icons::FORK,
        "globe" => &icons::GLOBE,
        "grid" => &icons::GRID,
        "key" => &icons::KEY,
        "mic" => &icons::MIC,
        "palette" => &icons::PALETTE,
        "pin" => &icons::PIN,
        "pip" => &icons::PIP,
        "pulse" => &icons::PULSE,
        "search" => &icons::SEARCH,
        "send" => &icons::SEND,
        "shield" => &icons::SHIELD,
        "star" => &icons::STAR,
        "terminal" => &icons::TERMINAL,
        "users" => &icons::USERS,
        _ => &icons::TILES,
    }
}

fn group_lead(group: &str) -> &'static str {
    match group {
        "Agents & automation" => {
            "Let Pi share out its work, run it in the background, or start it later."
        }
        "Communication" => "How Pi asks you things, and where else you can reach it.",
        "Work & safety" => "What Pi can use while it works, and what keeps it in check.",
        "Creation & display" => "What Pi can show you besides text.",
        "Tools & system" => "How Pi uses its tools, and how Pi Pocket looks after itself.",
        _ => "The rest of what comes with Pi Pocket.",
    }
}

fn words(content: impl Into<String>, style: TextStyle, color: Color) -> El {
    text(content.into()).font(style).color(color).flow()
}

/// A step's title, which takes the focus as the step shows: a screen reader says where the person
/// is.
fn heading(step: &str, title: &str, lead: &str, k: &Kit, t: &PocketTokens) -> El {
    col()
        .w_full()
        .min_w(0.0)
        .gap(8.0)
        .pb(24.0)
        .child(
            words(title, k.text(TITLE), t.text)
                .key(format!("setup-title-{step}"))
                .role("heading")
                .focusable(true)
                .no_focus_ring()
                .autofocus(),
        )
        .child(words(lead, k.text(LEAD), t.muted))
}

fn note(content: impl Into<String>, k: &Kit, t: &PocketTokens) -> El {
    words(content, k.ty.body, t.muted)
}

/// A line under a row: an error, a warning, or what it lacks.
fn aside(content: impl Into<String>, color: Color, k: &Kit) -> El {
    words(content, k.text(LINE), color)
}

/// The walkthrough takes the whole window: the app behind it is not drawn.
pub(crate) fn render_setup(s: &DesktopState, k: &Kit, window: (f32, f32), top: f32) -> El {
    let t = k.ext::<PocketTokens>();
    let (steps, at) = s.setup_steps();
    let step = steps[at].as_str();
    let content = match step {
        "welcome" => welcome(s, k, &t),
        "provider" => provider(s, k, &t),
        "look" => look(s, k, &t),
        "device" => device(s, k, &t),
        "finish" => finish(s, k, &t),
        _ => group(s, step_group(step).unwrap_or_default(), k, &t),
    };
    let body = col()
        .key(format!("setup-body-{step}"))
        .w_full()
        .min_w(0.0)
        .min_h(0.0)
        .grow(1.0)
        .shrink()
        .scroll(ScrollSpec::default())
        .child(
            col()
                .w_full()
                .min_w(0.0)
                .min_h_frac(1.0)
                .items_center()
                .px(24.0)
                .pt(20.0)
                .pb(32.0)
                .child(content.w_full().max_w(CONTENT_W)),
        )
        .pocket_scroll_bar(k);
    let panel = col()
        .key("setup-panel")
        .role("main")
        .label("Set up Pi Pocket")
        .w(PANEL.0.min(window.0 - 48.0))
        .h(PANEL.1.min(window.1 - top - 48.0))
        .min_h(0.0)
        .radius(t.r_window)
        .border(1.0, t.hair)
        .clip_rounded(t.r_window)
        .fill(t.pane)
        .child(head(s, &steps, at, k, &t))
        .child(body)
        .child(foot(s, &steps, at, k, &t));
    col()
        .key("setup")
        .w_full()
        .min_h(0.0)
        .center()
        .fill(t.desk)
        .child(panel)
}

fn head(s: &DesktopState, steps: &[String], at: usize, k: &Kit, t: &PocketTokens) -> El {
    let last = at + 1 == steps.len();
    let mut left = row().w(130.0);
    if at > 0 {
        left = left.child(sheet_button(
            el().key("setup-back")
                .size(40.0, 40.0)
                .center()
                .radius(t.r_control)
                .hover_fill(k.c.hover)
                .help("Back")
                .child(icons::svg(&icons::BACK, 18.0, t.muted).a11y_hidden()),
            "Back",
            false,
            k,
            DesktopState::setup_back,
        ));
    }
    let mut progress = row()
        .key("setup-progress")
        .role("group")
        .label(format!("Step {} of {}", at + 1, steps.len()))
        .gap(5.0)
        .items_center();
    for index in 0..steps.len() {
        let (width, color) = match index.cmp(&at) {
            std::cmp::Ordering::Equal => (16.0, t.text),
            std::cmp::Ordering::Less => (6.0, t.muted),
            std::cmp::Ordering::Greater => (6.0, t.hair_strong),
        };
        progress = progress.child(el().size(width, 6.0).radius(t.r_pill).fill(color));
    }
    let mut right = row().w(130.0).justify_end();
    if !last && (at > 0 || s.setup_reopened()) {
        let label = if s.setup_reopened() {
            "Close"
        } else {
            "Skip the rest"
        };
        right = right.child(quiet_button("setup-skip", label, k, t, DesktopState::end_setup));
    }
    row()
        .w_full()
        .min_h(64.0)
        .px(16.0)
        .items_center()
        .justify_between()
        .child(left)
        .child(progress)
        .child(right)
}

fn quiet_button(
    key: &'static str,
    label: &str,
    k: &Kit,
    t: &PocketTokens,
    on_press: impl Fn(&mut DesktopState) + 'static,
) -> El {
    let body = row()
        .key(key)
        .min_h(40.0)
        .px(12.0)
        .items_center()
        .radius(t.r_control)
        .hover_fill(k.c.hover)
        .press_fill(k.c.pressed)
        .child(text(label).font(k.ty.ui_medium).color(t.muted));
    sheet_button(body, label, false, k, on_press)
}

fn signed_in(s: &DesktopState) -> Vec<&str> {
    s.app
        .providers
        .iter()
        .filter(|p| p.configured && p.needs_sign_in.is_none())
        .map(|p| p.name.as_str())
        .collect()
}

fn foot(s: &DesktopState, steps: &[String], at: usize, k: &Kit, t: &PocketTokens) -> El {
    let again = s.setup_reopened();
    let last = at + 1 == steps.len();
    let passing = steps[at] == "provider" && signed_in(s).is_empty();
    let label = match (at, last) {
        (_, true) if s.setup.ending => "Saving…",
        (_, true) if again => "Done",
        (_, true) => "Open Pi Pocket",
        (0, _) if !again => "Get started",
        // Signing in is what that screen is for: going on without it is the quiet way.
        _ if passing => "Skip for now",
        _ => "Continue",
    };
    let (message, color) = match &s.setup.end_error {
        Some(error) => (error.as_str(), t.err),
        None if !s.app.connection.is_connected() => (
            "Not connected to the server. Changes cannot be saved until it is back.",
            t.muted,
        ),
        None => ("", t.muted),
    };
    let mut said = col().min_w(0.0).grow(1.0);
    if !message.is_empty() {
        said = said.child(words(message, k.text(LINE), color).key("setup-message").role("status"));
    }
    let mut foot = row()
        .key("setup-foot")
        .w_full()
        .max_w(CONTENT_W + 48.0)
        .min_w(0.0)
        .px(24.0)
        .pt(16.0)
        .pb(24.0)
        .gap(8.0)
        .self_center()
        .items_center();
    if at > 0 || !message.is_empty() {
        foot = foot.child(said);
    } else {
        foot = foot.justify_center();
    }
    if at == 0 && !again {
        // What a new profile has on by itself is no choice of anyone.
        let stock = s
            .app
            .server_meta
            .choices
            .as_ref()
            .is_none_or(|choices| choices.on.iter().all(|file| file == "updates.ts"));
        let label = if stock { "Skip, keep stock Pi" } else { "Skip" };
        foot = foot.child(quiet_button(
            "setup-skip-all",
            label,
            k,
            t,
            DesktopState::end_setup,
        ));
    }
    let next = row()
        .key("setup-next")
        .min_w(140.0)
        .min_h(44.0)
        .px(16.0)
        .center()
        .radius(t.r_control);
    let next = if passing {
        next.border(1.0, t.hair_strong)
            .fill(t.card)
            .hover_fill(k.c.hover)
            .child(text(label).font(k.ty.body_medium).color(t.text))
    } else {
        next.fill(t.brand_fill)
            .hover_fill(t.brand_fill_hover)
            .press_fill(t.brand_fill_pressed)
            .child(text(label).font(k.ty.body_medium).color(t.brand_fill_ink))
    };
    foot.child(sheet_button(
        next,
        label,
        false,
        k,
        DesktopState::setup_forward,
    ))
}

fn welcome(s: &DesktopState, k: &Kit, t: &PocketTokens) -> El {
    let (title, lead) = if s.setup_reopened() {
        (
            "Set up features",
            ["See everything Pi Pocket can do,", "and change what is on."],
        )
    } else {
        (
            "Welcome to Pi Pocket",
            ["Pi Pocket starts as stock Pi. You choose", "what it does, one feature at a time."],
        )
    };
    col()
        .grow(1.0)
        .center()
        .gap(12.0)
        .pb(48.0)
        .child(
            text("π")
                .font(k.text(TextStyle::new(56.0, 500.0).mono().lh(64.0)))
                .color(t.brand)
                .a11y_hidden(),
        )
        .child(
            text(title)
                .key("setup-title-welcome")
                .font(k.text(HERO))
                .color(t.text)
                .role("heading")
                .focusable(true)
                .no_focus_ring()
                .autofocus(),
        )
        .child(
            col()
                .items_center()
                .children(lead.map(|line| text(line).font(k.text(LEAD)).color(t.muted))),
        )
}

fn provider(s: &DesktopState, k: &Kit, t: &PocketTokens) -> El {
    let signed_in = signed_in(s);
    let mut body = col().min_w(0.0).child(heading(
        "provider",
        "Connect a model provider",
        "Pi needs one to answer. Sign in with a subscription, or use an API key.",
        k,
        t,
    ));
    if !signed_in.is_empty() {
        body = body.child(
            row()
                .key("setup-signed-in")
                .w_full()
                .min_w(0.0)
                .mb(16.0)
                .padding(16.0)
                .gap(10.0)
                .items_center()
                .radius(t.r_card)
                .border(1.0, t.hair_strong)
                .fill(t.card)
                .child(icons::svg(&icons::CHECK, 18.0, t.ok).a11y_hidden())
                .child(words(
                    format!("Signed in to {}.", in_words(&signed_in)),
                    k.ty.body,
                    t.text,
                )),
        );
    }
    let label = if signed_in.is_empty() {
        "Choose a provider"
    } else {
        "Add another provider"
    };
    body.child(row().child(compact_btn("setup-providers", label, k, t, open_providers)))
}

fn open_providers(s: &mut DesktopState) {
    s.app.active_modal = Some(ActiveModal::Providers);
    s.dispatch(AppAction::LoadProviders);
}

/// Over the features: that the list could not be read, or, before there is one, that it loads.
fn list_status(s: &DesktopState, k: &Kit, t: &PocketTokens) -> Option<El> {
    let listed = s.app.extensions.is_some();
    let Some(error) = &s.setup.load_error else {
        return (!listed).then(|| note("Loading features…", k, t));
    };
    let what = if listed {
        "This list can be out of date."
    } else {
        "The features could not be loaded."
    };
    Some(
        col()
            .key("setup-load-error")
            .w_full()
            .min_w(0.0)
            .gap(12.0)
            .pb(16.0)
            .child(aside(format!("{what} {error}"), t.err, k).role("alert"))
            .child(row().child(compact_btn(
                "setup-retry",
                "Try again",
                k,
                t,
                DesktopState::load_setup,
            ))),
    )
}

fn group(s: &DesktopState, group: &str, k: &Kit, t: &PocketTokens) -> El {
    let body = col()
        .min_w(0.0)
        .child(heading(group, group, group_lead(group), k, t))
        .children(list_status(s, k, t));
    let Some(modules) = s.setup_modules() else {
        return body;
    };
    let mut list = col()
        .key("setup-features")
        .role("list")
        .w_full()
        .min_w(0.0)
        .border_sides([0.0, 0.0, 1.0, 0.0], t.hair);
    for row in feature_rows(&modules) {
        if row.group() == group {
            list = list.child(feature(s, &row, &modules, k, t));
        }
    }
    body.child(list)
}

fn feature(
    s: &DesktopState,
    feature: &FeatureRow<'_>,
    modules: &[ExtensionModuleRow],
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let module = feature.module;
    let file = module.file.clone();
    let open = s.setup.expanded.contains(&file);
    let running = s.setup.asked.contains_key(&file);
    let missing = missing_needs(feature.needs(), modules);
    let names: Vec<&str> = missing.iter().map(|(_, title, _)| *title).collect();
    let names = in_words(&names);
    let line = feature.line();

    let mut said = col()
        .grow(1.0)
        .min_w(0.0)
        .gap(2.0)
        .child(
            row()
                .gap(5.0)
                .items_center()
                .child(text(module.title.clone()).font(k.text(NAME)).color(t.text))
                .child(
                    icons::svg(
                        if open {
                            &icons::CHEVRON_DOWN
                        } else {
                            &icons::CHEVRON_RIGHT
                        },
                        13.0,
                        t.faint,
                    )
                    .a11y_hidden(),
                ),
        )
        .child(words(line.clone(), k.text(LINE), t.muted));
    if !missing.is_empty() && !module.enabled {
        said = said.child(words(format!("Needs {names}"), k.ty.ui, t.body));
    }
    let details_file = file.clone();
    let opener = headless::Button::new(kit_focus_ring(
        row()
            .key(format!("setup-open-{file}"))
            .grow(1.0)
            .min_w(0.0)
            .py(12.0)
            .gap(16.0)
            .items_center()
            .radius(t.r_control)
            .child(icons::svg(feature_icon(&file), 20.0, t.muted).a11y_hidden())
            .child(said)
            .cursor(Cursor::Pointer)
            .hit(),
        k,
    ))
    .label(format!("{}. {line}", module.title))
    .expanded(open)
    .press_on_return(true)
    .on_press(move |st: &mut DesktopState| {
        if !st.setup.expanded.remove(&details_file) {
            st.setup.expanded.insert(details_file.clone());
        }
    })
    .build();

    let flip_file = file.clone();
    let enabled = module.enabled;
    let asks = switch_question(module).is_some();
    let switch = sheet_toggle(
        switch_track(enabled, t)
            .key(format!("setup-switch-{file}"))
            .opacity(if running { 0.55 } else { 1.0 }),
        module.title.clone(),
        None,
        enabled,
        k,
        move |st: &mut DesktopState| {
            if !asks {
                st.switch_feature(&flip_file, !enabled);
            } else if st.setup.asking.as_deref() == Some(&flip_file) {
                st.setup.asking = None;
            } else {
                st.setup.asking = Some(flip_file.clone());
            }
        },
    );

    let mut under = Vec::new();
    if let Some((_, error)) = s.setup.failed.get(&file) {
        under.push(aside(error, t.err, k).role("alert"));
    }
    if module.enabled
        && let Some(error) = &module.error
    {
        let error = format!("It is on, but it did not load: {error}");
        under.push(aside(error, t.err, k).role("alert"));
    }
    if module.enabled && !missing.is_empty() {
        let mut lacks = row()
            .w_full()
            .min_w(0.0)
            .flex_wrap()
            .gap(10.0)
            .items_center()
            .child(aside(format!("It does nothing without {names}."), t.warn, k));
        for (need, title, module) in &missing {
            // One that asks first is turned on at its own row.
            if module.is_none_or(|module| switch_question(module).is_some()) {
                continue;
            }
            let need = need.to_string();
            lacks = lacks.child(compact_btn(
                format!("setup-need-{file}-{need}"),
                &format!("Turn on {title}"),
                k,
                t,
                move |st| st.switch_feature(&need, true),
            ));
        }
        under.push(lacks);
    }
    if file == "guard.ts" && module.enabled {
        under.extend(guard_setup(s, module, k, t));
    }
    if s.setup.asking.as_ref() == Some(&file)
        && let Some([question, keep, go]) = switch_question(module)
    {
        let go_file = file.clone();
        under.push(
            col()
                .key(format!("setup-question-{file}"))
                .w_full()
                .min_w(0.0)
                .padding(14.0)
                .gap(12.0)
                .radius(t.r_card)
                .fill(t.warn_soft)
                .border(1.0, t.warn.alpha(0.55))
                .child(aside(question, t.text, k))
                .child(
                    row()
                        .gap(8.0)
                        .child(
                            compact_btn("setup-keep", keep, k, t, |st| st.setup.asking = None)
                                .autofocus(),
                        )
                        .child(compact_btn("setup-go", go, k, t, move |st| {
                            st.switch_feature(&go_file, !enabled);
                        })),
                ),
        );
    }
    if open {
        under.push(details(feature, modules, k, t));
    }

    let mut item = col()
        .key(format!("setup-feature-{file}"))
        .role("listitem")
        .w_full()
        .min_w(0.0)
        .border_sides([1.0, 0.0, 0.0, 0.0], t.hair)
        .child(
            row()
                .w_full()
                .min_w(0.0)
                .min_h(68.0)
                .gap(16.0)
                .items_center()
                .child(opener)
                .child(switch),
        );
    if !under.is_empty() {
        item = item.child(
            col()
                .w_full()
                .min_w(0.0)
                .pl(INDENT)
                .pb(14.0)
                .gap(12.0)
                .children(under),
        );
    }
    item
}

/// What a feature is, once its row is open.
fn details(
    feature: &FeatureRow<'_>,
    modules: &[ExtensionModuleRow],
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let labelled = |label: &str, content: String| {
        col()
            .w_full()
            .min_w(0.0)
            .gap(1.0)
            .child(text(label).font(k.ty.small).color(t.muted))
            .child(words(content, k.ty.body, t.body))
    };
    let does = feature
        .text
        .map_or_else(|| summary_of(feature.module), |text| text.does.clone());
    let mut body = col()
        .w_full()
        .min_w(0.0)
        .gap(10.0)
        .child(words(does, k.ty.body, t.body));
    if let Some(helps) = feature.text.and_then(|text| text.helps.as_ref()) {
        body = body.child(words(helps, k.ty.body, t.body));
    }
    if let Some(note) = feature.text.and_then(|text| text.note.as_ref()) {
        body = body.child(labelled("Good to know", note.clone()));
    }
    if !feature.needs().is_empty() {
        let missing = missing_needs(feature.needs(), modules);
        let needs: Vec<String> = feature
            .needs()
            .iter()
            .map(|file| {
                let title = modules.iter().find(|module| module.file == *file);
                let title = title.map_or(file.trim_end_matches(".ts"), |module| &module.title);
                let off = missing.iter().any(|(each, ..)| each == file);
                format!("{title} ({})", if off { "off" } else { "on" })
            })
            .collect();
        let needs: Vec<&str> = needs.iter().map(String::as_str).collect();
        body = body.child(labelled("Needs", in_words(&needs)));
    }
    body
}

/// Lancet Guard once it is on: why it does not run here, and its model to set up.
fn guard_setup(
    s: &DesktopState,
    module: &ExtensionModuleRow,
    k: &Kit,
    t: &PocketTokens,
) -> Vec<El> {
    let Some(guard) = s.app.extensions.as_ref().map(|ext| &ext.guard) else {
        return Vec::new();
    };
    let model = guard.model.as_ref();
    let said = |name: &str| model.and_then(|model| model.get(name)?.as_str());
    let (state, detail) = (said("state").unwrap_or("ready"), said("detail"));
    let mut out = Vec::new();
    if let Some(warning) = guard_warning(module, guard) {
        out.push(aside(warning, t.warn, k));
    }
    if state == "ready" {
        return out;
    }
    let installs = detail.is_some_and(|detail| detail.starts_with("Installs "));
    let detail = if state == "missing" && !installs {
        "Not downloaded (~113 MB from GitHub, checksum-verified, shared with Pi)."
    } else {
        detail.unwrap_or_default()
    };
    let color = if state == "failed" { t.warn } else { t.muted };
    let mut setup = row()
        .key("setup-guard-model")
        .w_full()
        .min_w(0.0)
        .gap(12.0)
        .items_center()
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .child(text(if installs { "Lancet Guard setup" } else { "LANCET model" })
                    .font(k.ty.ui_medium)
                    .color(t.text))
                .child(aside(detail, color, k)),
        );
    if !matches!(state, "downloading" | "unavailable") {
        let label = match state {
            "failed" => "Try again",
            _ if installs => "Set up",
            _ => "Download",
        };
        setup = setup.child(compact_btn("setup-guard-start", label, k, t, |st| {
            st.dispatch(AppAction::InstallGuardModel);
        }));
    } else if state == "downloading" {
        setup = setup.child(working_mark::working_mark(
            working_mark::WorkingKind::Spinner,
            14.0,
            t.muted,
            "setup-guard-working",
            t,
        ));
    }
    out.push(setup);
    out
}

fn look(s: &DesktopState, k: &Kit, t: &PocketTokens) -> El {
    let mut body = col().min_w(0.0).child(heading(
        "look",
        "Choose a look",
        "For this device only. Appearance has more themes and settings.",
        k,
        t,
    ));
    body = body.child(overlays::appearance::render_setup_palettes(s, s.setup.all_colors, k, t));
    if !s.setup.all_colors {
        body = body.child(row().pt(16.0).child(compact_btn(
            "setup-all-colors",
            "Show all colors",
            k,
            t,
            |st| st.setup.all_colors = true,
        )));
    }
    let mut sizes = row().gap(6.0).role("group").label("Text size");
    for (size, label) in [(13.0, "13"), (15.0, "15"), (17.0, "17"), (20.0, "20")] {
        let on = s.app.font_size == pp_state::conversation_text_size(size);
        sizes = sizes.child(choice_pill(
            format!("setup-size-{label}"),
            label,
            on,
            k,
            t,
            move |st| overlays::appearance::apply_text_size(st, size),
        ));
    }
    body.child(
        row()
            .w_full()
            .mt(24.0)
            .pt(20.0)
            .items_center()
            .justify_between()
            .border_sides([1.0, 0.0, 0.0, 0.0], t.hair)
            .child(text("Text size").font(k.text(NAME)).color(t.text))
            .child(sizes),
    )
}

fn device(s: &DesktopState, k: &Kit, t: &PocketTokens) -> El {
    let on = s.app.notify_prefs.enabled;
    let line = "Hear from this device when Pi finishes, or waits for your answer.";
    let content = row()
        .key("setup-notifications")
        .w_full()
        .min_w(0.0)
        .min_h(68.0)
        .py(14.0)
        .gap(16.0)
        .items_center()
        .border_sides([1.0, 0.0, 1.0, 0.0], t.hair)
        .child(icons::svg(&icons::ALERT, 20.0, t.muted).a11y_hidden())
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(2.0)
                .child(text("Notifications").font(k.text(NAME)).color(t.text))
                .child(words(line, k.text(LINE), t.muted)),
        )
        .child(switch_track(on, t));
    col()
        .min_w(0.0)
        .child(heading(
            "device",
            "On this device",
            "Only for the device you are on now. It can wait.",
            k,
            t,
        ))
        .child(sheet_toggle(
            content,
            "Notifications on this device",
            Some(line),
            on,
            k,
            |st| {
                st.app.notify_prefs.enabled = !st.app.notify_prefs.enabled;
                st.save_prefs();
            },
        ))
}

fn finish(s: &DesktopState, k: &Kit, t: &PocketTokens) -> El {
    let modules = s.setup_modules();
    let rows = feature_rows(modules.as_deref().unwrap_or_default());
    let on: Vec<_> = rows.iter().filter(|row| row.module.enabled).collect();
    let lead = match (&modules, on.len()) {
        (None, _) => String::new(),
        (_, 0) => "Every feature is off. You have stock Pi until you change that.".into(),
        (_, 1) => "1 feature is on. The rest stay off.".into(),
        (_, count) => format!("{count} features are on. The rest stay off."),
    };
    let mut body = col()
        .min_w(0.0)
        .gap(14.0)
        .child(heading("finish", "All set", &lead, k, t))
        .children(list_status(s, k, t));
    if !on.is_empty() {
        let mut list = el()
            .key("setup-summary")
            .role("list")
            .label("Features that are on")
            .w_full()
            .auto_fill_columns(240.0)
            .gap(12.0)
            .pb(14.0);
        for row_on in on {
            let module = row_on.module;
            let missing = missing_needs(row_on.needs(), modules.as_deref().unwrap_or_default());
            let lack = if let Some(error) = &module.error {
                Some(format!("did not load: {error}"))
            } else if missing.is_empty() {
                let guard = s.app.extensions.as_ref().map(|ext| &ext.guard);
                guard.and_then(|guard| guard_warning(module, guard))
            } else {
                let names: Vec<&str> = missing.iter().map(|(_, title, _)| *title).collect();
                Some(format!("needs {}", in_words(&names)))
            };
            let mut said = col()
                .grow(1.0)
                .min_w(0.0)
                .child(words(&module.title, k.ty.body, t.text));
            if let Some(lack) = lack {
                said = said.child(words(lack, k.ty.ui, t.warn));
            }
            list = list.child(
                row()
                    .role("listitem")
                    .min_w(0.0)
                    .gap(12.0)
                    .items_center()
                    .child(icons::svg(feature_icon(&module.file), 17.0, t.muted).a11y_hidden())
                    .child(said),
            );
        }
        body = body.child(list);
    }
    // Also when every sign-in there is has expired.
    if s.app
        .models
        .iter()
        .all(|model| model.sign_in == Some(true))
    {
        body = body.child(
            row()
                .key("setup-no-provider")
                .w_full()
                .min_w(0.0)
                .gap(12.0)
                .flex_wrap()
                .items_center()
                .child(note(
                    "Pi cannot answer yet: no model provider is signed in.",
                    k,
                    t,
                ))
                .child(compact_btn("setup-connect", "Connect one", k, t, |st| {
                    st.go_to_step("provider");
                })),
        );
    }
    body.child(note(
        "To change any of this later, choose Set up features in the launcher or in Tools.",
        k,
        t,
    ))
}
