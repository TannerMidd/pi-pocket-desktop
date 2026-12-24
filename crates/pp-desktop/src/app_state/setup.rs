//! The first-run walkthrough (web `web/onboarding.js`, `onboarding-model.js`): who sees it, its
//! steps, the place kept in it, and its switches. The screens are in `ui/setup.rs`.

use std::collections::{HashMap, HashSet};

use pp_protocol::types::{ExtensionModuleRow, ExtensionsResponse, GuardStatus};
use pp_state::{ActiveModal, AppAction};
use pp_state::features::{FEATURES, FeatureText};

use super::DesktopState;
use crate::worker::BackendCommand;

/// The group of a built-in feature that the catalog does not know, from a newer server.
const OTHER: &str = "Other features";

/// What turning on a Claude subscription risks (web `extension-inspector.js`).
pub(crate) const CLAUDE_RISK: &str = "Anthropic's terms forbid using Claude through scripts or other automated means, except with an API key or where Anthropic explicitly allows it. Its help pages say third-party apps can use your subscription limits, but its servers often bill such requests as extra usage. This makes Pi Pocket's requests look like Claude Code's. Anthropic could refuse them, bill them, or act on your account. Turn it on only if you accept that risk.";

const OFFLINE: &str = "Not connected to the server.";

#[derive(Debug, Default)]
pub struct SetupState {
    /// Opened by hand ("Set up features"), from a profile that is set up already.
    pub open: bool,
    /// The step the person is at. The prefs keep it for a new profile, so a restart goes on there.
    pub step: Option<String>,
    /// The switches on their way, by module file, and where each goes.
    pub asked: HashMap<String, bool>,
    /// Where a switch that did not go through was to go, and why it did not, by module file.
    pub failed: HashMap<String, (bool, String)>,
    /// The rows that show what the feature is.
    pub expanded: HashSet<String>,
    /// The row that asks before it switches.
    pub asking: Option<String>,
    pub all_colors: bool,
    pub ending: bool,
    pub end_error: Option<String>,
    pub load_error: Option<String>,
    /// Counts the requests for the list: an answer to an older one can have an old state.
    load: u64,
    /// The request whose answer is shown.
    shown: u64,
    /// The switches that the server answered, until the list is read again.
    settling: Vec<Settling>,
}

#[derive(Debug)]
struct Settling {
    load: u64,
    file: String,
    enabled: bool,
    error: Option<String>,
}

/// A step: `welcome`, `provider`, `features:<group>`, `look`, `device`, or `finish`.
pub fn step_group(step: &str) -> Option<&str> {
    step.strip_prefix("features:")
}

/// A feature with a switch: what comes with Pi Pocket. The system prompt is always on, and the
/// extensions that people add ask for trust, in Extensions.
pub struct FeatureRow<'a> {
    pub module: &'a ExtensionModuleRow,
    pub text: Option<&'static FeatureText>,
}

impl FeatureRow<'_> {
    pub fn group(&self) -> &str {
        self.text.map_or(OTHER, |text| &text.group)
    }

    pub fn line(&self) -> String {
        self.text
            .map_or_else(|| summary_of(self.module), |text| text.line.clone())
    }

    pub fn needs(&self) -> &[String] {
        self.text.map_or(&[], |text| &text.needs)
    }
}

/// The module's own summary, without its title in front.
pub fn summary_of(module: &ExtensionModuleRow) -> String {
    let summary = module.summary.as_str();
    let lower = summary.to_lowercase();
    let title = format!("{}: ", module.title.to_lowercase());
    let skip = [format!("the {title}"), title]
        .iter()
        .find(|start| lower.starts_with(start.as_str()))
        .map_or(0, String::len);
    let line = summary.get(skip..).unwrap_or(summary);
    let mut chars = line.chars();
    chars
        .next()
        .map(|first| first.to_uppercase().chain(chars).collect())
        .unwrap_or_default()
}

pub fn feature_rows(modules: &[ExtensionModuleRow]) -> Vec<FeatureRow<'_>> {
    let place = |row: &FeatureRow<'_>| {
        let known = FEATURES
            .features
            .iter()
            .position(|text| text.file == row.module.file)
            .unwrap_or(FEATURES.features.len());
        (known, row.module.title.clone())
    };
    let mut rows: Vec<_> = modules
        .iter()
        .filter(|module| module.source == "built-in" && !module.required)
        .map(|module| FeatureRow {
            module,
            text: FEATURES.get(&module.file),
        })
        .collect();
    rows.sort_by_cached_key(place);
    rows
}

/// The steps in order. `modules` is `None` until the server lists them. The step the person is at
/// (`here`) stays while they are there.
pub fn steps_for(modules: Option<&[ExtensionModuleRow]>, here: &str) -> Vec<String> {
    let rows = modules.map(feature_rows);
    let mut steps = vec!["welcome".to_string(), "provider".to_string()];
    for group in &FEATURES.groups {
        let step = format!("features:{group}");
        let shown = match &rows {
            Some(rows) => rows.iter().any(|row| row.group() == group),
            None => step == here || FEATURES.features.iter().any(|text| text.group == *group),
        };
        if shown {
            steps.push(step);
        }
    }
    steps.extend(["look", "device", "finish"].map(str::to_string));
    steps
}

/// The needed modules that are off: each one's file, its title, and whether the server has it.
pub fn missing_needs<'a>(
    needs: &'a [String],
    modules: &'a [ExtensionModuleRow],
) -> Vec<(&'a str, &'a str, Option<&'a ExtensionModuleRow>)> {
    needs
        .iter()
        .map(|file| (file, modules.iter().find(|module| module.file == *file)))
        .filter(|(_, module)| !module.is_some_and(|module| module.enabled))
        .map(|(file, module)| {
            let title = module.map_or(file.trim_end_matches(".ts"), |module| &module.title);
            (file.as_str(), title, module)
        })
        .collect()
}

/// "Relay", "Relay and PiP", "Relay, PiP, and Browser".
pub fn in_words(names: &[&str]) -> String {
    match names {
        [rest @ .., last] if rest.len() > 1 => format!("{}, and {last}", rest.join(", ")),
        _ => names.join(" and "),
    }
}

/// The question a switch asks first, here and in Extensions: the text, the way back, and the way
/// on (web `switchQuestion`).
pub fn switch_question(module: &ExtensionModuleRow) -> Option<[&'static str; 3]> {
    if module.source == "drop-in" {
        return (!module.enabled).then_some([
            "It runs inside the server with your rights, in every session. Lancet Guard does not check its code. Turn it on only if you trust its code.",
            "Not now",
            "Turn on",
        ]);
    }
    match (module.file.as_str(), module.enabled) {
        ("guard.ts", true) => Some([
            "bash, background, write, and edit calls will run without checks in every session here. Pi's own setting stays as it is.",
            "Keep it on",
            "Turn off",
        ]),
        ("anthropic-subscription.ts", false) => Some([
            CLAUDE_RISK,
            "Not now",
            "Turn on",
        ]),
        _ => None,
    }
}

/// Why Lancet Guard does not check calls here while its switch is on, or `None` when it checks.
/// `guard` is Pi's own setting (`ExtensionsResponse::guard`), not what applies here (`AppState::guard`).
pub fn guard_warning(module: &ExtensionModuleRow, guard: &GuardStatus) -> Option<String> {
    if module.file != "guard.ts" || !module.enabled {
        None
    } else if !guard.available {
        Some(
            guard
                .detail
                .clone()
                .unwrap_or_else(|| "Lancet Guard is not set up, so it checks nothing yet.".into()),
        )
    } else if !guard.enabled {
        Some("Off in Pi's own settings (~/.pi/lancet-guard.json), so it does not run here either.".into())
    } else {
        None
    }
}

impl DesktopState {
    /// The server waits for this owner to set up a new profile. Nobody else is told.
    fn setup_waits(&self) -> bool {
        self.app.user.role == "owner"
            && self.app.server_meta.onboarding.as_deref() == Some("pending")
    }

    /// The walkthrough takes the whole window: the app behind it is not drawn, and its shortcuts
    /// wait.
    pub fn setup_shown(&self) -> bool {
        self.setup_waits() || (self.setup.open && self.app.user.role == "owner")
    }

    /// Opened by hand, from a profile that is set up already.
    pub fn setup_reopened(&self) -> bool {
        !self.setup_waits()
    }

    pub fn setup_modules(&self) -> Option<Vec<ExtensionModuleRow>> {
        let mut modules = self.app.extensions.as_ref()?.modules.clone();
        for module in &mut modules {
            if let Some(&enabled) = self.setup.asked.get(&module.file) {
                module.enabled = enabled;
            }
        }
        Some(modules)
    }

    pub fn setup_steps(&self) -> (Vec<String>, usize) {
        let here = self.setup.step.as_deref().unwrap_or("welcome");
        let modules = self.app.extensions.as_ref().map(|ext| &ext.modules[..]);
        let steps = steps_for(modules, here);
        let at = steps.iter().position(|step| step == here).unwrap_or(0);
        (steps, at)
    }

    pub fn open_setup(&mut self) {
        if self.app.user.role != "owner" {
            return;
        }
        self.reset_setup(true);
        self.app.active_modal = None;
        self.overlay = None;
        self.app.launcher_open = false;
        self.load_setup();
    }

    /// Starts again, but the switches on their way go on.
    fn reset_setup(&mut self, open: bool) {
        let was = std::mem::take(&mut *self.setup);
        *self.setup = SetupState {
            open,
            asked: was.asked,
            load: was.load,
            shown: was.shown,
            settling: was.settling,
            ..SetupState::default()
        };
    }

    /// The connection changed: no answer to an older request comes, or counts. Nothing is sent
    /// again; the list read after the next `hello` shows what reached the server.
    pub(crate) fn drop_setup_requests(&mut self) {
        self.setup.asked.clear();
        self.setup.settling.clear();
        self.setup.ending = false;
        self.setup.shown = self.setup.load;
    }

    /// Another server or person: starts new, but an older answer still never counts.
    pub(crate) fn forget_setup(&mut self) {
        let load = self.setup.load;
        *self.setup = SetupState {
            load,
            shown: load,
            ..SetupState::default()
        };
    }

    pub fn load_setup(&mut self) {
        self.load_features();
        self.dispatch(AppAction::LoadProviders);
    }

    /// Reads the list of features again.
    pub(crate) fn load_features(&mut self) {
        self.setup.load += 1;
        self.send_command(BackendCommand::LoadFeatures {
            load: self.setup.load,
        });
    }

    pub fn go_to_step(&mut self, step: &str) {
        self.setup.step = Some(step.to_string());
        self.setup.end_error = None;
        self.setup.asking = None;
        self.app.preview_palette_id = None;
        self.save_prefs();
    }

    pub fn setup_forward(&mut self) {
        let (steps, at) = self.setup_steps();
        match steps.get(at + 1) {
            Some(next) => self.go_to_step(next),
            None => self.end_setup(),
        }
    }

    pub fn setup_back(&mut self) {
        let (steps, at) = self.setup_steps();
        if let Some(step) = at.checked_sub(1).and_then(|at| steps.get(at)) {
            self.go_to_step(step);
        }
    }

    /// Skipped or finished. The server keeps that a new profile is done; until it has said so, the
    /// walkthrough stays. Every choice applied as it was made.
    pub fn end_setup(&mut self) {
        if self.setup_reopened() {
            self.close_setup();
        } else if !self.app.connection.is_connected() {
            self.setup.end_error = Some(format!("This could not be saved. {OFFLINE}"));
        } else if !self.setup.ending {
            self.setup.ending = true;
            self.setup.end_error = None;
            self.send_command(BackendCommand::FinishSetup);
        }
    }

    fn close_setup(&mut self) {
        self.reset_setup(false);
        self.app.preview_palette_id = None;
        self.save_prefs();
    }

    pub(crate) fn on_setup_finished(&mut self, result: Result<String, String>) {
        self.setup.ending = false;
        match result {
            Ok(state) => {
                self.app.server_meta.onboarding = Some(state);
                self.close_setup();
                self.run_named_action("go-home");
            }
            Err(error) => {
                self.setup.end_error = Some(format!("This could not be saved. {error}"));
            }
        }
    }

    pub fn switch_feature(&mut self, file: &str, enabled: bool) {
        if self.setup.asked.contains_key(file) {
            return;
        }
        self.setup.asking = None;
        self.setup.failed.remove(file);
        if !self.app.connection.is_connected() {
            self.feature_failed(file, enabled, OFFLINE);
            return;
        }
        self.setup.asked.insert(file.to_string(), enabled);
        self.send_command(BackendCommand::SwitchFeature {
            file: file.to_string(),
            enabled,
        });
    }

    fn feature_failed(&mut self, file: &str, enabled: bool, error: &str) {
        let modules = self.app.extensions.as_ref().map(|ext| &ext.modules);
        let module = modules.and_then(|list| list.iter().find(|module| module.file == file));
        let title = module.map_or(file, |module| &module.title);
        let way = if enabled { "on" } else { "off" };
        // The change can have reached the server all the same.
        let arrived = module.is_some_and(|module| module.enabled == enabled);
        let text = if !arrived {
            format!("Could not turn {way} {title}. {error}")
        } else if let Some(error) = module.and_then(|module| module.error.as_ref()) {
            format!("{title} is on, but it did not load: {error}")
        } else {
            return;
        };
        let group = FEATURES.get(file).map_or(OTHER, |text| &text.group);
        // The person went on meanwhile: a switch never holds them back.
        if self.setup.step.as_deref().and_then(step_group) != Some(group) {
            self.app.push_notice("error", text.clone());
        }
        // One that did not load is on: its row says that by itself (`module.error`).
        if !arrived {
            self.setup.failed.insert(file.to_string(), (enabled, text));
        }
    }

    /// The server answered a switch. Its state comes from the list, read again: another window can
    /// have changed it since.
    pub(crate) fn on_feature_switched(&mut self, file: String, enabled: bool, error: Option<String>) {
        self.load_features();
        self.setup.settling.push(Settling {
            load: self.setup.load,
            file,
            enabled,
            error,
        });
    }

    /// Every list comes from here: an answer to an older request never takes the place of a newer
    /// one's.
    pub(crate) fn on_features_loaded(
        &mut self,
        load: u64,
        result: Result<ExtensionsResponse, String>,
    ) {
        if load > self.setup.shown {
            self.setup.shown = load;
            self.setup.load_error = result.as_ref().err().cloned();
            if let Some(error) = &self.setup.load_error
                && self.app.active_modal == Some(ActiveModal::Extensions)
            {
                self.app
                    .push_notice("error", format!("Could not load the extensions. {error}"));
            }
            if let Ok(list) = result {
                // A switch that failed, or lost its answer, and is where the person wanted it.
                self.setup.failed.retain(|file, (enabled, _)| {
                    !list
                        .modules
                        .iter()
                        .any(|module| module.file == *file && module.enabled == *enabled)
                });
                self.app.extensions = Some(list);
            }
        }
        for done in self.setup.settling.extract_if(.., |each| each.load == load).collect::<Vec<_>>() {
            self.setup.asked.remove(&done.file);
            if let Some(error) = done.error {
                self.feature_failed(&done.file, done.enabled, &error);
            }
        }
    }

    /// After a `hello`: a switch in another window, or while this one was away, changes the list.
    pub(crate) fn sync_setup_after_hello(&mut self) {
        if self.setup_shown() {
            self.load_setup();
        } else if self.app.extensions.is_some() {
            self.load_features();
        }
    }

    /// The server tells everyone about a switch ("Owner turned Browser on."). Here the switch
    /// itself says it.
    pub(crate) fn drop_switch_notices(&mut self) {
        if self.setup_shown() {
            let me = &self.app.user.name;
            let modules = self.app.extensions.as_ref().map_or(&[][..], |ext| &ext.modules);
            self.app.notices.retain(|notice| {
                let Some(said) = notice
                    .message
                    .strip_prefix(me.as_str())
                    .and_then(|rest| rest.strip_prefix(" turned "))
                else {
                    return true;
                };
                let title = said
                    .strip_suffix(" on.")
                    .or_else(|| said.strip_suffix(" off."));
                !modules.iter().any(|module| title == Some(&module.title))
            });
        }
    }

    /// The place to keep for a new profile. One opened by hand never opens by itself another day.
    pub(crate) fn kept_setup_step(&self) -> Option<String> {
        self.setup.step.clone().filter(|_| !self.setup.open)
    }
}

#[cfg(test)]
mod tests {
    use pp_protocol::ServerEvent;
    use pp_protocol::types::GuardDisplayState;
    use pp_state::ConnectionStatus;
    use tokio::sync::mpsc::{UnboundedReceiver, unbounded_channel};

    use super::*;
    use crate::worker::BackendEvent;

    fn module(file: &str, enabled: bool) -> ExtensionModuleRow {
        serde_json::from_value(serde_json::json!({
            "file": file,
            "title": file.trim_end_matches(".ts"),
            "source": "built-in",
            "summary": format!("The {}: does a thing.", file.trim_end_matches(".ts")),
            "enabled": enabled,
            "required": file == "prompt.ts",
        }))
        .unwrap()
    }

    fn list(rows: &[(&str, bool)]) -> ExtensionsResponse {
        ExtensionsResponse {
            modules: rows.iter().map(|(file, on)| module(file, *on)).collect(),
            ..ExtensionsResponse::default()
        }
    }

    fn new_profile() -> (DesktopState, UnboundedReceiver<BackendCommand>) {
        let (tx, rx) = unbounded_channel();
        let mut st = DesktopState::new_with_demo(Some(tx), None, false);
        st.app.connection_id = Some("c1".into());
        st.app.connection = ConnectionStatus::Connected {
            url: "http://127.0.0.1:1".into(),
        };
        st.app.user.role = "owner".into();
        st.app.server_meta.onboarding = Some("pending".into());
        st.app.extensions = Some(list(&[
            ("prompt.ts", true),
            ("plan.ts", false),
            ("memory.ts", false),
            ("agent-teams.ts", false),
            ("brand-new.ts", false),
        ]));
        (st, rx)
    }

    fn drain(rx: &mut UnboundedReceiver<BackendCommand>) -> Vec<BackendCommand> {
        std::iter::from_fn(|| rx.try_recv().ok()).collect()
    }

    #[test]
    fn it_opens_by_itself_for_the_owner_of_a_new_profile_only() {
        let (mut st, _rx) = new_profile();
        assert!(st.setup_shown());
        st.app.user.role = "guest".into();
        assert!(!st.setup_shown());
        st.open_setup();
        assert!(!st.setup_shown());
        st.app.user.role = "owner".into();
        for state in [None, Some("done".to_string())] {
            st.app.server_meta.onboarding = state;
            assert!(!st.setup_shown());
        }
        st.open_setup();
        assert!(st.setup_shown() && st.setup_reopened());
        st.end_setup();
        assert!(!st.setup_shown());
    }

    #[test]
    fn the_steps_are_the_groups_that_the_server_has() {
        let (mut st, _rx) = new_profile();
        let (steps, at) = st.setup_steps();
        assert_eq!(
            steps,
            [
                "welcome",
                "provider",
                "features:Agents & automation",
                "features:Work & safety",
                "features:Other features",
                "look",
                "device",
                "finish"
            ]
        );
        assert_eq!(at, 0);
        st.setup_forward();
        st.setup_forward();
        st.setup_forward();
        assert_eq!(st.setup.step.as_deref(), Some("features:Work & safety"));
        st.setup_back();
        assert_eq!(st.setup.step.as_deref(), Some("features:Agents & automation"));

        let modules = &st.app.extensions.as_ref().unwrap().modules;
        let rows = feature_rows(modules);
        let files: Vec<_> = rows.iter().map(|row| row.module.file.as_str()).collect();
        assert_eq!(files, ["agent-teams.ts", "plan.ts", "memory.ts", "brand-new.ts"]);
        assert_eq!(rows[3].line(), "Does a thing.");
        // Before the server lists its modules, every known group is a step.
        assert_eq!(steps_for(None, "welcome").len(), 10);
    }

    /// The server answers a switch, and then the request for the list.
    fn answer(st: &mut DesktopState, file: &str, enabled: bool, error: Option<&str>, now: bool) {
        st.on_feature_switched(file.into(), enabled, error.map(str::to_string));
        st.on_features_loaded(st.setup.load, Ok(list(&[(file, now)])));
    }

    #[test]
    fn a_failed_switch_shows_the_real_state() {
        let (mut st, mut rx) = new_profile();
        st.go_to_step("features:Work & safety");
        drain(&mut rx);
        st.switch_feature("plan.ts", true);
        st.switch_feature("plan.ts", false);
        assert!(matches!(
            &drain(&mut rx)[..],
            [BackendCommand::SwitchFeature { file, enabled: true }] if file == "plan.ts"
        ));
        let on = |st: &DesktopState| {
            let modules = st.setup_modules().unwrap();
            modules.iter().find(|m| m.file == "plan.ts").unwrap().enabled
        };
        assert!(on(&st), "the switch shows where it goes");
        answer(&mut st, "plan.ts", true, Some("No answer."), false);
        assert!(!on(&st));
        assert_eq!(
            st.setup.failed["plan.ts"].1,
            "Could not turn on plan. No answer."
        );

        // The change reached the server although its answer did not come back.
        st.switch_feature("plan.ts", true);
        assert!(st.setup.failed.is_empty());
        answer(&mut st, "plan.ts", true, Some("No answer."), true);
        assert!(on(&st) && st.setup.failed.is_empty());

        // A later list has it where the person wanted it.
        st.switch_feature("plan.ts", false);
        answer(&mut st, "plan.ts", false, Some("No answer."), true);
        assert!(!st.setup.failed.is_empty());
        st.load_features();
        st.on_features_loaded(st.setup.load, Ok(list(&[("plan.ts", false)])));
        assert!(st.setup.failed.is_empty());
    }

    #[test]
    fn the_newest_list_wins() {
        let (mut st, _rx) = new_profile();
        st.load_features();
        let old = st.setup.load;
        st.switch_feature("plan.ts", true);
        st.on_feature_switched("plan.ts".into(), true, None);
        let new = st.setup.load;
        assert!(st.setup.asked.contains_key("plan.ts"), "until the list is read again");
        st.on_features_loaded(new, Ok(list(&[("plan.ts", true)])));
        assert!(st.setup.asked.is_empty());
        st.on_features_loaded(old, Ok(list(&[("plan.ts", false)])));
        st.on_features_loaded(old, Err("No answer.".into()));
        assert!(st.app.extensions.as_ref().unwrap().modules[0].enabled);
        assert_eq!(st.setup.load_error, None);

        // The list stays when it cannot be read again, and the switch still comes to rest.
        st.switch_feature("plan.ts", false);
        st.on_feature_switched("plan.ts".into(), false, None);
        st.on_features_loaded(st.setup.load, Err("No answer.".into()));
        assert!(st.setup.asked.is_empty() && st.app.extensions.is_some());
        assert_eq!(st.setup.load_error.as_deref(), Some("No answer."));
    }

    #[test]
    fn it_ends_only_once_the_server_knows() {
        let (mut st, mut rx) = new_profile();
        st.go_to_step("look");
        assert_eq!(st.kept_setup_step().as_deref(), Some("look"));
        st.end_setup();
        st.end_setup();
        let sent = drain(&mut rx);
        assert_eq!(
            sent.iter()
                .filter(|cmd| matches!(cmd, BackendCommand::FinishSetup))
                .count(),
            1
        );
        st.on_setup_finished(Err("No answer.".into()));
        assert!(st.setup_shown());
        assert_eq!(
            st.setup.end_error.as_deref(),
            Some("This could not be saved. No answer.")
        );
        st.end_setup();
        st.on_setup_finished(Ok("done".into()));
        assert!(!st.setup_shown());
        assert_eq!(st.kept_setup_step(), None);
    }

    #[test]
    fn the_guard_does_not_protect_until_it_is_ready() {
        let guard = GuardStatus {
            detail: Some("Its model is not downloaded.".into()),
            ..GuardStatus::default()
        };
        let on = module("guard.ts", true);
        assert_eq!(
            guard_warning(&on, &guard).as_deref(),
            Some("Its model is not downloaded.")
        );
        let ready = GuardStatus {
            available: true,
            enabled: true,
            ..GuardStatus::default()
        };
        assert_eq!(guard_warning(&on, &ready), None);
        assert_eq!(guard_warning(&module("guard.ts", false), &guard), None);
        assert!(switch_question(&on).is_some());
    }

    /// A `hello` of this server, on connection `connection`.
    fn hello(connection: &str, onboarding: &str, guard: serde_json::Value) -> BackendEvent {
        let hello = serde_json::from_value(serde_json::json!({
            "connection": connection,
            "user": { "id": "u1", "name": "Ann", "role": "owner" },
            "server": { "onboarding": onboarding },
            "guard": guard,
        }))
        .unwrap();
        BackendEvent::Server(ServerEvent::Hello(Box::new(hello)))
    }

    #[test]
    fn the_guard_shows_what_applies_here_not_pi_s_own_setting() {
        let detail = "Lancet Guard is off in Pi Pocket.";
        for (global, local) in [(true, true), (true, false), (false, true), (false, false)] {
            let (mut st, _rx) = new_profile();
            st.app.user.id = "u1".into();
            // As the server answers: `hello` has both settings, the list has Pi's own.
            let here = if local {
                serde_json::json!({ "available": true, "enabled": global })
            } else {
                serde_json::json!({ "available": true, "enabled": false, "detail": detail })
            };
            st.take_backend_event(hello("c1", "pending", here));
            let mut ext = list(&[("guard.ts", local)]);
            ext.guard = GuardStatus {
                available: true,
                enabled: global,
                ..GuardStatus::default()
            };
            st.on_features_loaded(st.setup.load, Ok(ext));

            let active = st.app.guard.display_state() == GuardDisplayState::Active;
            assert_eq!(active, global && local, "global {global}, local {local}");
            let ext = st.app.extensions.as_ref().unwrap();
            assert_eq!(ext.guard.enabled, global, "the setup shows Pi's own setting");
            let warns = guard_warning(&ext.modules[0], &ext.guard).is_some();
            assert_eq!(warns, local && !global);
        }
    }

    #[test]
    fn a_lost_connection_leaves_nothing_pending() {
        let (mut st, mut rx) = new_profile();
        st.app.user.id = "u1".into();
        let url = "http://127.0.0.1:1";
        st.app.server_url = url.into();
        st.switch_feature("plan.ts", true);
        st.end_setup();
        let before = st.setup.load;
        drain(&mut rx);

        // Another `hello` on the same connection comes before the answers: they still count.
        st.take_backend_event(hello("c1", "pending", serde_json::json!({})));
        assert!(st.setup.ending && st.setup.asked.contains_key("plan.ts"));

        st.take_backend_event(BackendEvent::Server(ServerEvent::Reconnecting {
            attempt: 1,
            reason: "gone".into(),
        }));
        assert!(!st.setup.ending && st.setup.asked.is_empty());
        st.take_backend_event(BackendEvent::Server(ServerEvent::Connected { url: url.into() }));
        drain(&mut rx);
        st.take_backend_event(hello("c2", "pending", serde_json::json!({})));
        let sent = drain(&mut rx);
        assert!(sent.iter().any(|cmd| matches!(cmd, BackendCommand::LoadFeatures { .. })));
        assert!(
            !sent.iter().any(|cmd| matches!(
                cmd,
                BackendCommand::SwitchFeature { .. } | BackendCommand::FinishSetup
            )),
            "a change is never sent again"
        );

        // An answer of the old connection does not count.
        st.on_features_loaded(before, Ok(list(&[])));
        assert!(!st.app.extensions.as_ref().unwrap().modules.is_empty());

        st.end_setup();
        assert!(
            drain(&mut rx)
                .iter()
                .any(|cmd| matches!(cmd, BackendCommand::FinishSetup))
        );
    }

    #[test]
    fn a_change_in_extensions_reads_the_list_again_in_order() {
        let (mut st, mut rx) = new_profile();
        st.load_features();
        let old = st.setup.load;
        drain(&mut rx);
        st.take_backend_event(BackendEvent::Server(ServerEvent::ExtensionsChanged));
        let sent = drain(&mut rx);
        let [BackendCommand::LoadFeatures { load }] = sent[..] else {
            panic!("one request for the list: {sent:?}");
        };
        st.on_features_loaded(load, Ok(list(&[("plan.ts", true)])));
        st.on_features_loaded(old, Ok(list(&[("plan.ts", false)])));
        assert!(st.app.extensions.as_ref().unwrap().modules[0].enabled);

        // Another server: an answer of the first one still does not count.
        st.load_features();
        let first = st.setup.load;
        st.forget_server_scope();
        st.on_features_loaded(first, Ok(list(&[("plan.ts", true)])));
        assert!(st.app.extensions.is_none());
    }

    #[test]
    fn only_the_notice_of_an_own_switch_is_dropped() {
        let (mut st, _rx) = new_profile();
        st.app.user.name = "Ann".into();
        st.app.notices.clear();
        for text in ["Ann turned plan on.", "Ann turned the lights off.", "Bob turned plan off."] {
            st.app.push_notice("info", text.to_string());
        }
        st.drop_switch_notices();
        let left: Vec<_> = st.app.notices.iter().map(|n| n.message.as_str()).collect();
        assert_eq!(left, ["Ann turned the lights off.", "Bob turned plan off."]);
    }

    #[test]
    fn needs_are_in_words() {
        let modules = [module("artifacts.ts", false), module("pip.ts", true)];
        let needs = ["artifacts.ts", "pip.ts", "gone.ts"].map(str::to_string);
        let missing = missing_needs(&needs, &modules);
        let titles: Vec<_> = missing.iter().map(|(_, title, _)| *title).collect();
        assert_eq!(titles, ["artifacts", "gone"]);
        assert_eq!(in_words(&titles), "artifacts and gone");
        assert_eq!(in_words(&["a", "b", "c"]), "a, b, and c");
    }
}
