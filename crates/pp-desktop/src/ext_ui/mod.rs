//! Extension browser screens and the desktop.
//!
//! An extension can ship a browser module (`web.client(…)` on the server). The server lists the
//! modules that a person may load in `ServerMeta::ui` (`ExtensionUiModuleInfo`). The web app runs
//! them as JavaScript (`pi-pocket/web/extension-ui.js`, the `pocket.*` hooks). The desktop cannot
//! run them. It draws some built-in modules natively instead (the table `NATIVE_PORTS`). Every
//! other module gets a notice and an "Open in web app" action.

pub(crate) mod classifier_hub;
pub(crate) mod slots;
pub(crate) mod surfaces;

use std::collections::{HashMap, HashSet};

use pp_protocol::types::{ConversationId, ExtensionUiModuleInfo};

use crate::app_state::DesktopState;
use crate::worker::BackendCommand;

/// A built-in extension module whose browser screens the desktop draws natively.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NativePort {
    /// The module name as the server sends it (the extension file name without `.ts`).
    pub module: &'static str,
    /// Where the desktop shows what the browser module shows.
    pub place: &'static str,
}

/// Built-in modules with a native desktop port.
///
/// Add a row when a package ports a module (for example `pocket-relay`, `gondolin`, `hush`,
/// `pippen-voice`, `classifier-hub`: WORKPLAN design note 1). Keep the rows sorted by module.
pub const NATIVE_PORTS: &[NativePort] = &[
    NativePort {
        module: "agent-teams",
        place: "Team bar",
    },
    NativePort {
        module: "antigravity",
        place: "Antigravity runs and status pill",
    },
    NativePort {
        module: "ask-someone",
        place: "Questions for others and status pill",
    },
    NativePort {
        module: "classifier-hub",
        place: "Classifier Hub",
    },
    NativePort {
        module: "design",
        place: "Design Studio",
    },
    NativePort {
        module: "diagrams",
        place: "Mermaid diagrams in replies",
    },
    // The gallery is part of the web app's core today and sends no browser module. The row keeps
    // a future gallery module from being reported as unsupported.
    NativePort {
        module: "gallery",
        place: "Extensions → Gallery",
    },
    NativePort {
        module: "gondolin",
        place: "Sandbox (Gondolin)",
    },
    NativePort {
        module: "hush",
        place: "Hush",
    },
    NativePort {
        module: "pippen-voice",
        place: "Pocket Models (Pippen voice)",
    },
    NativePort {
        module: "pocket-relay",
        place: "Relay",
    },
    NativePort {
        module: "session-cleanup",
        place: "Remove & clean up",
    },
    NativePort {
        module: "session-tags",
        place: "Session tags in the sidebar",
    },
    NativePort {
        module: "updates",
        place: "Extensions → Updates",
    },
];

/// The native port of a module, if the desktop has one.
pub fn native_port(module: &str) -> Option<&'static NativePort> {
    NATIVE_PORTS.iter().find(|port| port.module == module)
}

pub fn has_native_port(module: &str) -> bool {
    native_port(module).is_some()
}

/// A browser module that the desktop cannot draw.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnsupportedModule {
    pub module: String,
    /// The title to show: the server's title, else the module name.
    pub title: String,
}

impl UnsupportedModule {
    fn from_info(info: &ExtensionUiModuleInfo) -> Self {
        let title = info.title.trim();
        Self {
            module: info.module.clone(),
            title: if title.is_empty() {
                info.module.clone()
            } else {
                title.to_string()
            },
        }
    }
}

/// The modules of `modules` that have no native port, in the server's order.
///
/// A module without a name is skipped. A module that the server lists twice shows once.
pub fn unsupported_modules(modules: &[ExtensionUiModuleInfo]) -> Vec<UnsupportedModule> {
    let mut seen = HashSet::new();
    modules
        .iter()
        .filter(|info| !info.module.trim().is_empty())
        .filter(|info| !has_native_port(&info.module))
        .filter(|info| seen.insert(info.module.as_str()))
        .map(UnsupportedModule::from_info)
        .collect()
}

/// Returns the unsupported browser-UI entry for `slug` if the server lists it in `ServerMeta::ui`
/// and the desktop has no native port for it.
pub fn unsupported_module_for(
    modules: &[ExtensionUiModuleInfo],
    slug: &str,
) -> Option<UnsupportedModule> {
    if slug.trim().is_empty() || has_native_port(slug) {
        return None;
    }
    modules
        .iter()
        .find(|info| info.module == slug)
        .map(UnsupportedModule::from_info)
}

/// Returns the native port for `slug` if the server lists it in `ServerMeta::ui` and the desktop
/// draws it natively.
pub fn native_port_for(
    modules: &[ExtensionUiModuleInfo],
    slug: &str,
) -> Option<&'static NativePort> {
    if !modules.iter().any(|info| info.module == slug) {
        return None;
    }
    native_port(slug)
}

pub const OPEN_IN_WEB_LABEL: &str = "Open in web app";
pub const DISMISS_LABEL: &str = "Got it";
/// Short marker shown in the Extensions sheet for modules whose browser part runs only in the web app.
pub const BROWSER_PART_LINE: &str = "Browser part: open in the web app";
/// Explanatory line under a module in the Extensions inspector.
pub const MODULE_LINE: &str = "Its screens run only in the web app.";

/// Per-server-origin tracking of unsupported-extension start-up notices (X-209).
///
/// `dismissed` is persisted in `LocalPrefs::dismissed_extension_notices` (bare origins only).
/// `notified_this_launch` stays in memory so a reconnect `hello` on the same server does not
/// re-push the toast before the first one is dismissed.
#[derive(Debug, Default)]
pub struct ExtensionNoticeState {
    dismissed: HashMap<String, Vec<String>>,
    notified_this_launch: HashMap<String, Vec<String>>,
}

impl ExtensionNoticeState {
    fn origin_key(server_url: &str) -> String {
        pp_state::normalize_origin(server_url).unwrap_or_default()
    }

    /// Loads persisted dismissed modules from `LocalPrefs::dismissed_extension_notices`.
    pub fn load_from_prefs(&mut self, dismissed: &HashMap<String, Vec<String>>) {
        self.dismissed.clear();
        for (origin, modules) in dismissed {
            if pp_state::normalize_origin(origin).as_deref() != Some(origin.as_str()) {
                continue;
            }
            let cleaned: Vec<String> = modules
                .iter()
                .map(|m| m.trim())
                .filter(|m| !m.is_empty())
                .map(ToOwned::to_owned)
                .collect();
            if !cleaned.is_empty() {
                self.dismissed.insert(origin.clone(), cleaned);
            }
        }
    }

    /// Exports dismissed modules for `LocalPrefs::dismissed_extension_notices`, keeping only
    /// bare normalized server origins so no token, path, or query reaches `prefs.json`.
    pub fn to_prefs(&self) -> HashMap<String, Vec<String>> {
        self.dismissed
            .iter()
            .filter(|(origin, modules)| {
                !modules.is_empty()
                    && pp_state::normalize_origin(origin).as_deref() == Some(origin.as_str())
            })
            .map(|(origin, modules)| (origin.clone(), modules.clone()))
            .collect()
    }

    fn unseen_for_sheet(
        &self,
        server_url: &str,
        modules: &[ExtensionUiModuleInfo],
    ) -> Option<UnsupportedNotice> {
        let unsupported = unsupported_modules(modules);
        let key = Self::origin_key(server_url);
        let dismissed = self.dismissed.get(&key).map(Vec::as_slice).unwrap_or(&[]);
        UnsupportedNotice::for_unseen(&unsupported, dismissed)
    }

    fn unseen_for_startup(
        &self,
        server_url: &str,
        modules: &[ExtensionUiModuleInfo],
    ) -> Option<UnsupportedNotice> {
        let unsupported = unsupported_modules(modules);
        let key = Self::origin_key(server_url);
        let mut seen: Vec<String> = self.dismissed.get(&key).cloned().unwrap_or_default();
        if let Some(notified) = self.notified_this_launch.get(&key) {
            for name in notified {
                if !seen.contains(name) {
                    seen.push(name.clone());
                }
            }
        }
        UnsupportedNotice::for_unseen(&unsupported, &seen)
    }

    /// Marks the modules in `notice` as already notified during this launch for `server_url`.
    pub fn mark_notified_this_launch(&mut self, server_url: &str, notice: &UnsupportedNotice) {
        let key = Self::origin_key(server_url);
        let entry = self.notified_this_launch.entry(key).or_default();
        *entry = notice.seen_after_dismiss(entry);
    }

    /// Marks `modules` as dismissed for `server_url` (or bare origin). Returns `true` if any
    /// new module was recorded.
    pub fn mark_dismissed(&mut self, server_url: &str, modules: &[String]) -> bool {
        let key = Self::origin_key(server_url);
        let entry = self.dismissed.entry(key).or_default();
        let mut changed = false;
        for raw in modules {
            let name = raw.trim();
            if !name.is_empty() && !entry.iter().any(|existing| existing == name) {
                entry.push(name.to_string());
                changed = true;
            }
        }
        changed
    }
}

/// Returns the unsupported-UI notice for any modules not yet dismissed on the current server
/// (used in Tools → Extensions).
pub fn unseen_unsupported_notice(s: &DesktopState) -> Option<UnsupportedNotice> {
    s.ext_notices
        .unseen_for_sheet(&s.app.server_url, &s.app.server_meta.ui)
}

/// Returns the start-up notice for any modules not yet dismissed or already notified this launch
/// on the current server (X-209).
pub fn unseen_startup_unsupported_notice(s: &DesktopState) -> Option<UnsupportedNotice> {
    s.ext_notices
        .unseen_for_startup(&s.app.server_url, &s.app.server_meta.ui)
}

/// Marks the modules in `notice` as dismissed for the current server and persists `LocalPrefs`.
pub fn dismiss_unsupported_notice(s: &mut DesktopState, notice: &UnsupportedNotice) {
    let modules: Vec<String> = notice.modules.iter().map(|m| m.module.clone()).collect();
    dismiss_unsupported_modules(s, None, &modules);
}

/// Marks `modules` as dismissed for `server_origin` (defaulting to `s.app.server_url`) and
/// persists `LocalPrefs` when anything changed.
pub fn dismiss_unsupported_modules(
    s: &mut DesktopState,
    server_origin: Option<&str>,
    modules: &[String],
) {
    let target = server_origin.unwrap_or(&s.app.server_url).to_string();
    if s.ext_notices.mark_dismissed(&target, modules) {
        s.save_prefs();
    }
}

/// Dispatches `BackendCommand::OpenInWebApp` for the active session (or `/` when none is open).
pub fn open_in_web_app(s: &mut DesktopState) {
    open_web_path(s, web_app_path(s.app.active_session));
}

/// Opens a path of this server in the system browser. An owner's browser signs in with a one-time
/// link; the access key is never in the address.
pub fn open_web_path(s: &mut DesktopState, target: String) {
    let owner = s.app.user.role.eq_ignore_ascii_case("owner")
        && crate::ui::server_compat::server_feature_available(
            s,
            crate::ui::server_compat::ServerFeature::SignInLink,
        );
    s.send_command(BackendCommand::OpenInWebApp { target, owner });
}

/// How many titles the notice names before it says "and N more".
const NAMED_MAX: usize = 3;

/// The one-time notice about modules that only the web app can show.
///
/// The notice names only modules that the person did not see in an earlier notice. The caller
/// keeps the seen module names per server (`seen_after_dismiss`), so a new module shows a notice
/// again, and a removed module does not.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnsupportedNotice {
    pub modules: Vec<UnsupportedModule>,
}

impl UnsupportedNotice {
    /// The notice for the modules not in `seen`, or none when there is nothing new.
    pub fn for_unseen(unsupported: &[UnsupportedModule], seen: &[String]) -> Option<Self> {
        let modules: Vec<UnsupportedModule> = unsupported
            .iter()
            .filter(|each| !seen.iter().any(|name| name == &each.module))
            .cloned()
            .collect();
        (!modules.is_empty()).then_some(Self { modules })
    }

    pub fn title(&self) -> &'static str {
        if self.modules.len() == 1 {
            "This extension screen runs only in the web app"
        } else {
            "These extension screens run only in the web app"
        }
    }

    pub fn body(&self) -> String {
        let names = name_list(&self.modules);
        if self.modules.len() == 1 {
            format!(
                "{names} adds screens that the desktop app cannot show. Open the web app to use them."
            )
        } else {
            format!(
                "{names} add screens that the desktop app cannot show. Open the web app to use them."
            )
        }
    }

    pub fn action_label(&self) -> &'static str {
        OPEN_IN_WEB_LABEL
    }

    pub fn dismiss_label(&self) -> &'static str {
        DISMISS_LABEL
    }

    /// The seen module names to keep after the person dismisses or acts on the notice.
    pub fn seen_after_dismiss(&self, seen: &[String]) -> Vec<String> {
        let mut out = seen.to_vec();
        for each in &self.modules {
            if !out.contains(&each.module) {
                out.push(each.module.clone());
            }
        }
        out
    }
}

/// "A", "A and B", "A, B, and C", or "A, B, C, and 2 more".
fn name_list(modules: &[UnsupportedModule]) -> String {
    let titles: Vec<&str> = modules.iter().map(|each| each.title.as_str()).collect();
    match titles.as_slice() {
        [] => String::new(),
        [one] => (*one).to_string(),
        [a, b] => format!("{a} and {b}"),
        _ if titles.len() <= NAMED_MAX => {
            let (last, rest) = titles.split_last().expect("three or more titles");
            format!("{}, and {last}", rest.join(", "))
        }
        _ => format!(
            "{}, and {} more",
            titles[..NAMED_MAX].join(", "),
            titles.len() - NAMED_MAX
        ),
    }
}

/// The web app page that loads extension browser modules for the current place.
///
/// The web app loads every browser module on every page, and it has no address for one module's
/// screen. So the target is the open session (`/s/<id>`) or the start page (`/`).
pub fn web_app_path(conversation: Option<ConversationId>) -> String {
    match conversation {
        Some(id) => get_page(format!("/s/{id}")),
        None => "/".to_string(),
    }
}

/// A page of the web app, which the system browser loads with GET. The `get_` name gives the
/// contract test (`pp-protocol/tests/contract.rs`) the method of the path.
pub(crate) fn get_page(path: String) -> String {
    path
}

/// The address that "Open in web app" opens in the system browser.
///
/// `server_url` is the server's base URL. `target_path` is a path on that server (see
/// `web_app_path`); anything else becomes `/`, as the server's `localPath` does. `sign_in_path` is
/// the `path` of `POST /api/sign-in-link` (`/login?once=<code>`, owner only): with it, the browser
/// signs in as the owner and then goes on to the target (`next`). Without it, the browser opens the
/// target and asks for sign-in if it has no session. None when `server_url` is not http or https.
pub fn open_in_web_url(
    server_url: &str,
    target_path: &str,
    sign_in_path: Option<&str>,
) -> Option<String> {
    // A query or fragment of the server address (it can hold a key) never goes to the browser.
    let base = server_url.split(['?', '#']).next()?;
    let base = base.trim().trim_end_matches('/');
    let rest = ["http://", "https://"].iter().find_map(|scheme| {
        let head = base.get(..scheme.len())?;
        head.eq_ignore_ascii_case(scheme)
            .then(|| &base[scheme.len()..])
    })?;
    if rest.is_empty() || rest.starts_with('/') {
        return None;
    }

    let target = local_path(target_path);
    let sign_in = sign_in_path
        .map(str::trim)
        .filter(|path| is_sign_in_path(path));

    let url = match sign_in {
        Some(path) if target == "/" => format!("{base}{path}"),
        Some(path) => format!("{base}{path}&next={}", encode_query_value(target)),
        None => format!("{base}{target}"),
    };
    crate::links::safe_web_url(&url).map(|_| url)
}

/// True for exactly what the server sends: `/login?once=<code>`, the code in base64url (SEC-FIX-1).
fn is_sign_in_path(path: &str) -> bool {
    path.strip_prefix("/login?once=").is_some_and(|code| {
        (1..=256).contains(&code.len())
            && code
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    })
}

/// A path on this server, never `//host` or `/\host`, which browsers read as another site.
fn local_path(path: &str) -> &str {
    let path = path.trim();
    let other_site = path.starts_with("//") || path.starts_with("/\\");
    if path.starts_with('/') && !other_site {
        path
    } else {
        "/"
    }
}

/// Percent-encodes a query value. Unreserved characters and `/` stay as they are.
fn encode_query_value(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for byte in value.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' | b'/' => {
                out.push(byte as char)
            }
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }
    out
}

/// Opens an `http:` or `https:` URL in the system browser.
///
/// Never includes the URL (which may carry a one-time sign-in code) in returned error messages.
/// The URL goes to no shell: `ShellExecuteW` on Windows (as Rune's `Tx::open_url` does), `open` or
/// `xdg-open` as 1 argument elsewhere. Only a URL that `crate::links::safe_web_url` accepts opens.
pub fn open_in_system_browser(url: &str) -> Result<(), String> {
    let Some(parsed) = crate::links::safe_web_url(url) else {
        return Err("Could not open web app: unsupported server URL.".to_string());
    };
    open_checked_url(parsed.as_str())
}

/// Opens a URL that `safe_web_url` accepted, with `ShellExecuteW` (no `cmd`, no shell syntax).
#[cfg(target_os = "windows")]
fn open_checked_url(url: &str) -> Result<(), String> {
    #[link(name = "shell32")]
    unsafe extern "system" {
        fn ShellExecuteW(
            hwnd: *mut core::ffi::c_void,
            operation: *const u16,
            file: *const u16,
            parameters: *const u16,
            directory: *const u16,
            show_cmd: i32,
        ) -> *mut core::ffi::c_void;
    }
    const SW_SHOWNORMAL: i32 = 1;
    let wide = |s: &str| s.encode_utf16().chain([0]).collect::<Vec<u16>>();
    let (verb, target) = (wide("open"), wide(url));
    // SAFETY: both strings end in NUL and outlive the call; the other pointers are null.
    let result = unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            verb.as_ptr(),
            target.as_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            SW_SHOWNORMAL,
        )
    };
    // A value above 32 is success.
    if result as usize > 32 {
        Ok(())
    } else {
        Err(format!(
            "Could not open web app in browser: ShellExecute returned {}",
            result as usize
        ))
    }
}

/// Opens a URL that `safe_web_url` accepted, as 1 argument of `open` or `xdg-open` (it starts with
/// `http`, so it is never read as an option).
#[cfg(not(target_os = "windows"))]
fn open_checked_url(url: &str) -> Result<(), String> {
    browser_command(url)
        .spawn()
        .map(|_| ())
        .map_err(|err| format!("Could not open web app in browser: {err}"))
}

/// The browser never gets this app's key and server address (SEC-08).
#[cfg(not(target_os = "windows"))]
fn browser_command(url: &str) -> std::process::Command {
    #[cfg(target_os = "macos")]
    let mut cmd = std::process::Command::new("open");
    #[cfg(not(target_os = "macos"))]
    let mut cmd = std::process::Command::new("xdg-open");
    cmd.arg(url)
        .env_remove("PI_POCKET_TOKEN")
        .env_remove("PI_POCKET_URL");

    cmd.stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    pp_protocol::proc_util::no_console(&mut cmd);
    cmd
}

#[cfg(test)]
mod tests {
    use super::*;

    fn info(module: &str, title: &str) -> ExtensionUiModuleInfo {
        ExtensionUiModuleInfo {
            module: module.to_string(),
            title: title.to_string(),
            url: format!("/x/{module}/1/index.js"),
            tools: Vec::new(),
        }
    }

    fn unsupported(module: &str, title: &str) -> UnsupportedModule {
        UnsupportedModule {
            module: module.to_string(),
            title: title.to_string(),
        }
    }

    #[test]
    fn table_has_the_built_in_ports_sorted_and_unique() {
        for module in [
            "antigravity",
            "ask-someone",
            "classifier-hub",
            "design",
            "session-tags",
            "updates",
            "session-cleanup",
            "gallery",
            "gondolin",
            "hush",
            "pocket-relay",
            "agent-teams",
            "diagrams",
        ] {
            assert!(has_native_port(module), "{module} must have a native port");
        }

        let names: Vec<&str> = NATIVE_PORTS.iter().map(|port| port.module).collect();
        let mut sorted = names.clone();
        sorted.sort_unstable();
        sorted.dedup();
        assert_eq!(names, sorted, "rows must be sorted and unique");
        assert!(NATIVE_PORTS.iter().all(|port| !port.place.is_empty()));
    }

    #[test]
    fn modules_without_a_port_are_not_in_the_table() {
        for module in ["change-atlas", "Design", ""] {
            assert!(!has_native_port(module), "{module:?} has no native port");
        }
        assert_eq!(
            native_port("design").map(|p| p.place),
            Some("Design Studio")
        );
        assert_eq!(
            native_port("classifier-hub").map(|p| p.place),
            Some("Classifier Hub")
        );
    }

    #[test]
    fn filter_keeps_only_modules_without_a_port_in_server_order() {
        let modules = vec![
            info("change-atlas", "Change Atlas"),
            info("design", "Design"),
            info("pocket-relay", "Pocket Relay"),
            info("session-tags", "Session tags"),
            info("mcp", ""),
            info("  ", "Blank"),
            info("change-atlas", "Change Atlas again"),
        ];

        let out = unsupported_modules(&modules);

        assert_eq!(
            out,
            vec![
                unsupported("change-atlas", "Change Atlas"),
                unsupported("mcp", "mcp"),
            ]
        );
    }

    #[test]
    fn filter_trims_titles() {
        let module = info("change-atlas", "  Change Atlas  ");

        let out = unsupported_modules(&[module]);

        assert_eq!(out[0].title, "Change Atlas");
    }

    #[test]
    fn filter_of_built_ins_only_is_empty() {
        let modules: Vec<ExtensionUiModuleInfo> = NATIVE_PORTS
            .iter()
            .map(|port| info(port.module, port.module))
            .collect();
        assert!(unsupported_modules(&modules).is_empty());
        assert!(unsupported_modules(&[]).is_empty());
    }

    #[test]
    fn filter_reads_the_server_hello_shape() {
        let raw = serde_json::json!([
            { "module": "change-atlas", "title": "Change Atlas", "url": "/x/change-atlas/3/index.js", "tools": ["change_atlas_scan"] },
            { "module": "antigravity", "title": "Antigravity", "url": "/x/antigravity/1/index.js" },
            { "module": "hush" }
        ]);
        let modules: Vec<ExtensionUiModuleInfo> = serde_json::from_value(raw).unwrap();

        let names: Vec<String> = unsupported_modules(&modules)
            .into_iter()
            .map(|each| each.title)
            .collect();

        assert_eq!(names, ["Change Atlas"]);
    }

    /// The `server.ui` list of `GET /api/me` on a throwaway server with the built-ins only
    /// (evidence `B0-11/live-hello.json`): every listed built-in now has a native port.
    #[test]
    fn filter_of_the_live_built_in_list() {
        let modules: Vec<ExtensionUiModuleInfo> = [
            ("diagrams", "Diagrams"),
            ("agent-teams", "Agent Teams"),
            ("pocket-relay", "Relay"),
            ("classifier-hub", "Classifier Hub"),
            ("session-cleanup", "Session cleanup"),
            ("updates", "Pi Pocket updates"),
            ("design", "Design"),
            ("session-tags", "Session tags"),
            ("antigravity", "Antigravity"),
            ("ask-someone", "Ask someone"),
        ]
        .into_iter()
        .map(|(module, title)| info(module, title))
        .collect();

        assert!(unsupported_modules(&modules).is_empty());
        assert!(UnsupportedNotice::for_unseen(&unsupported_modules(&modules), &[]).is_none());
    }

    #[test]
    fn notice_names_one_module() {
        let notice =
            UnsupportedNotice::for_unseen(&[unsupported("mcp", "MCP")], &[]).expect("notice");

        assert_eq!(
            notice.title(),
            "This extension screen runs only in the web app"
        );
        assert_eq!(
            notice.body(),
            "MCP adds screens that the desktop app cannot show. Open the web app to use them."
        );
        assert_eq!(notice.action_label(), "Open in web app");
        assert_eq!(notice.dismiss_label(), "Got it");
    }

    #[test]
    fn notice_lists_many_modules() {
        let two = [unsupported("a", "Alpha"), unsupported("b", "Beta")];
        let notice = UnsupportedNotice::for_unseen(&two, &[]).unwrap();
        assert_eq!(
            notice.title(),
            "These extension screens run only in the web app"
        );
        assert!(notice.body().starts_with("Alpha and Beta add screens"));

        let three = [
            unsupported("a", "Alpha"),
            unsupported("b", "Beta"),
            unsupported("c", "Gamma"),
        ];
        let notice = UnsupportedNotice::for_unseen(&three, &[]).unwrap();
        assert!(
            notice
                .body()
                .starts_with("Alpha, Beta, and Gamma add screens")
        );

        let five = [
            unsupported("a", "Alpha"),
            unsupported("b", "Beta"),
            unsupported("c", "Gamma"),
            unsupported("d", "Delta"),
            unsupported("e", "Epsilon"),
        ];
        let notice = UnsupportedNotice::for_unseen(&five, &[]).unwrap();
        assert!(
            notice
                .body()
                .starts_with("Alpha, Beta, Gamma, and 2 more add screens")
        );
    }

    #[test]
    fn notice_shows_once_per_module() {
        let first = [unsupported("a", "Alpha")];
        let notice = UnsupportedNotice::for_unseen(&first, &[]).unwrap();
        let seen = notice.seen_after_dismiss(&[]);
        assert_eq!(seen, ["a"]);
        assert!(UnsupportedNotice::for_unseen(&first, &seen).is_none());

        // A new module shows a notice that names only the new module.
        let later = [unsupported("a", "Alpha"), unsupported("b", "Beta")];
        let notice = UnsupportedNotice::for_unseen(&later, &seen).unwrap();
        assert_eq!(notice.modules, [unsupported("b", "Beta")]);
        let seen = notice.seen_after_dismiss(&seen);
        assert_eq!(seen, ["a", "b"]);

        // A removed module does not bring the notice back.
        assert!(UnsupportedNotice::for_unseen(&[unsupported("b", "Beta")], &seen).is_none());
        assert!(UnsupportedNotice::for_unseen(&[], &[]).is_none());
    }

    #[test]
    fn web_app_path_is_the_session_or_the_start_page() {
        assert_eq!(web_app_path(Some(12)), "/s/12");
        assert_eq!(web_app_path(None), "/");
    }

    #[test]
    fn open_url_without_sign_in_link() {
        assert_eq!(
            open_in_web_url("http://127.0.0.1:8787/", "/s/12", None).as_deref(),
            Some("http://127.0.0.1:8787/s/12")
        );
        assert_eq!(
            open_in_web_url("  https://pocket.example.com  ", "/", None).as_deref(),
            Some("https://pocket.example.com/")
        );
        assert_eq!(
            open_in_web_url("HTTP://Host:1", "/", None).as_deref(),
            Some("HTTP://Host:1/")
        );
    }

    #[test]
    fn open_url_with_sign_in_link_goes_on_to_the_target() {
        assert_eq!(
            open_in_web_url("http://127.0.0.1:8787", "/s/12", Some("/login?once=abc_-9"))
                .as_deref(),
            Some("http://127.0.0.1:8787/login?once=abc_-9&next=/s/12")
        );
        assert_eq!(
            open_in_web_url("http://127.0.0.1:8787", "/", Some("/login?once=abc")).as_deref(),
            Some("http://127.0.0.1:8787/login?once=abc")
        );
        assert_eq!(
            open_in_web_url("http://h:1", "/s/1?x=a b&y=1#e", Some("/login?once=c")).as_deref(),
            Some("http://h:1/login?once=c&next=/s/1%3Fx%3Da%20b%26y%3D1%23e")
        );
    }

    #[test]
    fn open_url_keeps_the_target_on_the_server() {
        for target in [
            "//evil.example",
            "/\\evil.example",
            "https://evil.example",
            "s/12",
            "",
        ] {
            assert_eq!(
                open_in_web_url("http://h:1", target, Some("/login?once=c")).as_deref(),
                Some("http://h:1/login?once=c"),
                "{target:?}"
            );
            assert_eq!(
                open_in_web_url("http://h:1", target, None).as_deref(),
                Some("http://h:1/"),
                "{target:?}"
            );
        }
    }

    #[test]
    fn open_url_ignores_a_sign_in_path_that_is_not_a_login_link() {
        assert_eq!(
            open_in_web_url(
                "http://h:1",
                "/s/2",
                Some("https://evil.example/login?once=c")
            )
            .as_deref(),
            Some("http://h:1/s/2")
        );
        assert_eq!(
            open_in_web_url("http://h:1", "/s/2", Some("")).as_deref(),
            Some("http://h:1/s/2")
        );
    }

    /// SEC-FIX-1: only `/login?once=<base64url>` is a sign-in path; shell syntax never reaches
    /// the URL.
    #[test]
    fn sec1_sign_in_path_is_only_a_login_code() {
        for bad in [
            "/login?once=c&calc.exe",
            "/login?once=c|calc",
            "/login?once=c^&calc",
            "/login?once=%COMSPEC%",
            "/login?once=c\"x",
            "/login?once=",
            "/login?x=1",
            "/login?once=c d",
            "/login?once=c&next=//evil",
        ] {
            assert_eq!(
                open_in_web_url("http://h:1", "/s/2", Some(bad)).as_deref(),
                Some("http://h:1/s/2"),
                "{bad:?}"
            );
        }
        let code = "AbC-_09xyzAbC-_09xyzAbC-_09xyzAbC-_09xyz123";
        assert_eq!(
            open_in_web_url("http://h:1", "/", Some(&format!("/login?once={code}"))),
            Some(format!("http://h:1/login?once={code}"))
        );
    }

    /// SEC-FIX-1: the built URL must pass `safe_web_url` (no user info, no bad host).
    #[test]
    fn sec1_built_url_is_a_safe_web_url() {
        for server in ["http://user:pw@h:1", "http://h h:1", "http://h:1\"x"] {
            assert_eq!(open_in_web_url(server, "/", None), None, "{server:?}");
        }
        for url in [
            "http://user@h/",
            "file:///etc/passwd",
            "http://h/\u{0}",
            "cmd /c calc",
        ] {
            assert!(open_in_system_browser(url).is_err(), "{url:?}");
        }
    }

    #[test]
    fn open_url_needs_an_http_server_url() {
        for server in ["", "   ", "ftp://h", "h:8787", "http://", "http:///x"] {
            assert_eq!(open_in_web_url(server, "/", None), None, "{server:?}");
        }
    }

    #[test]
    fn b222b_unsupported_module_for_and_native_port_for() {
        let modules = vec![
            info("design", "Design"),
            info("change-atlas", "Change Atlas"),
        ];
        assert!(unsupported_module_for(&modules, "design").is_none());
        assert_eq!(
            native_port_for(&modules, "design").map(|p| p.place),
            Some("Design Studio")
        );
        assert_eq!(
            unsupported_module_for(&modules, "change-atlas"),
            Some(unsupported("change-atlas", "Change Atlas"))
        );
        assert!(native_port_for(&modules, "change-atlas").is_none());
        assert!(unsupported_module_for(&modules, "not-listed").is_none());
        assert!(native_port_for(&modules, "antigravity").is_none());
    }

    #[cfg(not(target_os = "windows"))]
    #[test]
    fn the_browser_gets_no_key_from_the_environment() {
        let cmd = browser_command("http://h:1/");
        for name in ["PI_POCKET_TOKEN", "PI_POCKET_URL"] {
            assert!(
                cmd.get_envs().any(|(key, value)| key == name && value.is_none()),
                "{name}"
            );
        }
    }

    #[test]
    fn b222b_open_in_system_browser_rejects_non_http_without_leaking_url() {
        let secret = "file:///etc/passwd?once=secret-tok-999";
        let err = open_in_system_browser(secret).unwrap_err();
        assert!(
            !err.contains("secret-tok-999") && !err.contains("/etc/passwd"),
            "error must not leak the URL or code: {err}"
        );
    }

    #[test]
    fn b332a_p230_pocket_relay_has_native_port() {
        assert!(has_native_port("pocket-relay"));
        assert_eq!(native_port("pocket-relay").map(|p| p.place), Some("Relay"));

        let modules = vec![info("pocket-relay", "Relay")];
        assert!(unsupported_module_for(&modules, "pocket-relay").is_none());
        assert_eq!(
            native_port_for(&modules, "pocket-relay").map(|p| p.place),
            Some("Relay")
        );
        assert!(unsupported_modules(&modules).is_empty());
    }

    #[test]
    fn p151_hush_has_native_port() {
        assert!(has_native_port("hush"));
        assert_eq!(native_port("hush").map(|p| p.place), Some("Hush"));
        let modules = vec![info("hush", "Hush")];
        assert!(unsupported_module_for(&modules, "hush").is_none());
        assert_eq!(
            native_port_for(&modules, "hush").map(|p| p.place),
            Some("Hush")
        );
        assert!(unsupported_modules(&modules).is_empty());
    }

    #[test]
    fn b333a_p231_gondolin_has_native_port() {
        assert!(has_native_port("gondolin"));
        assert_eq!(
            native_port("gondolin").map(|p| p.place),
            Some("Sandbox (Gondolin)")
        );

        let modules = vec![info("gondolin", "Sandbox (Gondolin)")];
        assert!(unsupported_module_for(&modules, "gondolin").is_none());
        assert_eq!(
            native_port_for(&modules, "gondolin").map(|p| p.place),
            Some("Sandbox (Gondolin)")
        );
        assert!(unsupported_modules(&modules).is_empty());
    }
}
