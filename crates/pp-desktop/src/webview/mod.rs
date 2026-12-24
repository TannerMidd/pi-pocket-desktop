//! The web view that runs widget HTML inside the app.
//!
//! Rune draws the frame, the buttons and the menus. The system web view draws only the widget. The
//! widget page never gets the server address, a cookie or the access key: the app gives it the bytes
//! of 1 signed page through a private scheme, and passes the documented bridge messages on.

#[cfg(target_os = "macos")]
mod mac;
#[cfg(target_os = "macos")]
pub use mac::WebView;

/// Whether this build can run a widget in the app.
pub const AVAILABLE: bool = cfg!(target_os = "macos");

/// No web view on this system yet.
#[cfg(not(target_os = "macos"))]
pub struct WebView;

#[cfg(not(target_os = "macos"))]
#[allow(clippy::unused_self)]
impl WebView {
    pub fn new(_: Page, _: impl Fn(Event) + 'static) -> Option<Self> {
        None
    }
    pub fn size(&self) -> (f64, f64) {
        (0.0, 0.0)
    }
    pub fn set_dark(&self, _: bool) {}
    pub fn attach(&self, _: &rune::NativeView) -> bool {
        false
    }
    pub fn reply(&self, _: &str) {}
    pub fn minimize_window(&self) {}
    pub fn plays(&self) -> Option<bool> {
        None
    }
}

/// The scheme that only this module answers.
pub const SCHEME: &str = "pocket-widget";

/// One signed widget page, as the server sent it.
#[derive(Clone, Default)]
pub struct Page {
    /// `/widget/frame/<id>/<version>?t=<ticket>`: the page's bridge reads its own ticket from it.
    pub path: String,
    pub html: String,
    /// The server's `Content-Security-Policy` for the page. It has the sandbox.
    pub csp: String,
    /// What the page gets at its first paint, as JSON in its frame's name: the look and the device memory.
    pub start: String,
    /// The colour behind the page, as CSS.
    pub ground: String,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    /// The page's `ready` message, as JSON. The caller checks its ticket.
    Ready(String),
    /// A bridge message from the page, as JSON.
    Message(String),
    /// The person clicked a link to another site. Nothing opened.
    Link(String),
    /// The person typed or pasted a text in this page. Works with each server.
    Typed,
    /// The page tried to leave. The app stopped it.
    Blocked(String),
    /// A key with Command that is not for text editing: it belongs to the app, not to the page.
    Shortcut(char, bool),
    /// The system ended the page's process.
    Crashed,
}

/// The app's own document around the page. It has no script.
fn shell(page: &Page) -> String {
    let safe = |text: &str| text.replace('&', "&amp;").replace('"', "&quot;").replace('<', "&lt;");
    // As the web app: a page of the kit draws its own ground, another one gets the system's.
    let paper = if page.html.contains("id=\"pocket-kit\"") { "transparent" } else { "Canvas" };
    let ground: String = page.ground.chars().filter(|c| !"<>;{}\"".contains(*c)).collect();
    format!(
        "<!doctype html><meta name=color-scheme content=\"light dark\"><style>html,body,iframe\
         {{margin:0;border:0;width:100%;height:100%;display:block;overflow:hidden}}\
         html{{background:{ground}}}iframe{{background:{paper}}}</style>\
         <iframe name=\"{}\" sandbox=\"allow-scripts allow-modals\" referrerpolicy=no-referrer src=\"{SCHEME}://page{}\"></iframe>",
        safe(&page.start),
        safe(&page.path),
    )
}

const SHELL_CSP: &str = "default-src 'none'; style-src 'unsafe-inline'; frame-src pocket-widget:; base-uri 'none'; form-action 'none'";

/// Runs in a script world of its own, in the app's document: the page cannot see or call it.
const HOST_SCRIPT: &str = r#"(() => {
    if (top !== window) return;
    const post = (kind, data) => webkit.messageHandlers.pocket.postMessage({ kind, data });
    let port;
    addEventListener("message", (event) => {
        const frame = document.querySelector("iframe");
        const data = event.data;
        if (port || !frame || event.source !== frame.contentWindow || event.origin !== "null" ||
            data?.channel !== "pocket-html-widget" || data.kind !== "ready" || event.ports.length !== 1) return;
        port = event.ports[0];
        port.onmessage = ({ data }) => {
            let text;
            try { text = JSON.stringify(data); } catch { return; }
            if (typeof text !== "string") return;
            if (text.length <= 2200000) post("message", text);
            // Too much to pass on, but the app must know that it is there.
            else if (data?.kind === "drafts") post("message", JSON.stringify({ channel: data.channel, kind: "drafts", value: { long: text.length } }));
        };
        post("ready", JSON.stringify(data));
    });
    globalThis.pocketReply = (text) => port?.postMessage(JSON.parse(text));
})()"#;

/// Also in the app's script world, in the page's frame: reports a real click on a link, and 1 time that the person
/// typed or pasted a text. It never reports the text.
const FRAME_SCRIPT: &str = r#"(() => {
    if (top === window) return;
    addEventListener("click", (event) => {
        if (!event.isTrusted || event.defaultPrevented) return;
        const link = event.composedPath().find((node) => node instanceof HTMLAnchorElement && node.href);
        if (!link || !/^https?:/.test(link.href)) return;
        event.preventDefault();
        webkit.messageHandlers.pocket.postMessage({ kind: "link", data: link.href });
    });
    const typed = (event) => {
        // A slider or a check mark sends an event of another class.
        if (!event.isTrusted || !(event instanceof InputEvent)) return;
        removeEventListener("input", typed, true);
        webkit.messageHandlers.pocket.postMessage({ kind: "typed", data: "" });
    };
    addEventListener("input", typed, true);
})()"#;
