//! `WKWebView`.
#![allow(unsafe_code)]

use super::{Event, FRAME_SCRIPT, HOST_SCRIPT, Page, SCHEME, SHELL_CSP, shell};
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, ProtocolObject, Sel};
use objc2::{AnyThread, DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send};
use objc2_app_kit::{
    NSApplication, NSAppearance, NSAppearanceCustomization, NSAppearanceNameAqua, NSAppearanceNameDarkAqua,
    NSEvent, NSEventMask, NSEventModifierFlags, NSResponder, NSView,
};
use objc2_foundation::{
    NSData, NSDictionary, NSError, NSHTTPURLResponse, NSObject, NSObjectProtocol, NSPoint, NSSize,
    NSString, NSURL, NSURLRequest, NSUndoManager, ns_string,
};
use objc2_web_kit::{
    WKAudiovisualMediaTypes, WKContentWorld, WKFrameInfo, WKInactiveSchedulingPolicy, WKMediaCaptureType, WKNavigationAction,
    WKNavigationActionPolicy, WKNavigationDelegate, WKPermissionDecision, WKScriptMessage,
    WKScriptMessageHandler, WKSecurityOrigin, WKUIDelegate, WKURLSchemeHandler, WKURLSchemeTask,
    WKUserContentController, WKUserScript, WKUserScriptInjectionTime, WKWebView,
    WKWebViewConfiguration, WKWebsiteDataStore,
};
use rune::NativeView;
use rune::raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::cell::{Cell, RefCell};
use std::ptr::NonNull;
use std::rc::Rc;

struct Ivars {
    page: Page,
    shell_sent: Cell<bool>,
    page_sent: Cell<bool>,
    on: Rc<dyn Fn(Event)>,
}

define_class!(
    // SAFETY: `NSObject` has no subclassing requirements, and `Host` does not implement `Drop`.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = Ivars]
    struct Host;

    unsafe impl NSObjectProtocol for Host {}

    unsafe impl WKURLSchemeHandler for Host {
        #[unsafe(method(webView:startURLSchemeTask:))]
        fn start(&self, _view: &WKWebView, task: &ProtocolObject<dyn WKURLSchemeTask>) {
            let Some(url) = (unsafe { task.request() }).URL() else { return };
            let at = url.absoluteString().map(|s| s.to_string()).unwrap_or_default();
            let iv = self.ivars();
            let base = format!("{SCHEME}://page");
            let (status, body, csp) = match at.strip_prefix(&base) {
                Some("/") if !iv.shell_sent.replace(true) => (200, shell(&iv.page), SHELL_CSP),
                Some(path) if path == iv.page.path && !iv.page_sent.replace(true) => {
                    (200, iv.page.html.clone(), iv.page.csp.as_str())
                }
                _ => (404, String::new(), "default-src 'none'"),
            };
            let headers = NSDictionary::from_slices(
                &[
                    ns_string!("Content-Type"),
                    ns_string!("Content-Security-Policy"),
                    ns_string!("Cache-Control"),
                    ns_string!("X-Content-Type-Options"),
                    ns_string!("Referrer-Policy"),
                ],
                &[
                    ns_string!("text/html; charset=utf-8"),
                    &*NSString::from_str(csp),
                    ns_string!("no-store"),
                    ns_string!("nosniff"),
                    ns_string!("no-referrer"),
                ],
            );
            let Some(response) = NSHTTPURLResponse::initWithURL_statusCode_HTTPVersion_headerFields(
                NSHTTPURLResponse::alloc(), &url, status, Some(ns_string!("HTTP/1.1")), Some(&headers),
            ) else { return };
            unsafe {
                task.didReceiveResponse(&response);
                task.didReceiveData(&NSData::with_bytes(body.as_bytes()));
                task.didFinish();
            }
        }

        #[unsafe(method(webView:stopURLSchemeTask:))]
        fn stop(&self, _view: &WKWebView, _task: &ProtocolObject<dyn WKURLSchemeTask>) {}
    }

    unsafe impl WKScriptMessageHandler for Host {
        #[unsafe(method(userContentController:didReceiveScriptMessage:))]
        fn message(&self, _c: &WKUserContentController, message: &WKScriptMessage) {
            let main = unsafe { message.frameInfo().isMainFrame() };
            let Ok(body) = (unsafe { message.body() }).downcast::<NSDictionary>() else { return };
            let text = |key: &NSString| {
                body.objectForKey(key).and_then(|v| v.downcast::<NSString>().ok()).map(|v| v.to_string())
            };
            let (Some(kind), Some(data)) = (text(ns_string!("kind")), text(ns_string!("data"))) else {
                return;
            };
            match (kind.as_str(), main) {
                ("ready", true) => (self.ivars().on)(Event::Ready(data)),
                ("message", true) => (self.ivars().on)(Event::Message(data)),
                ("link", false) => (self.ivars().on)(Event::Link(data)),
                ("typed", false) => (self.ivars().on)(Event::Typed),
                _ => {}
            }
        }
    }

    unsafe impl WKNavigationDelegate for Host {
        #[unsafe(method(webView:decidePolicyForNavigationAction:decisionHandler:))]
        fn decide(
            &self,
            _view: &WKWebView,
            action: &WKNavigationAction,
            decision: &block2::DynBlock<dyn Fn(WKNavigationActionPolicy)>,
        ) {
            let at = (unsafe { action.request() })
                .URL()
                .and_then(|u| u.absoluteString())
                .map(|s| s.to_string())
                .unwrap_or_default();
            let iv = self.ivars();
            let ours = at.strip_prefix(&format!("{SCHEME}://page")).is_some_and(|path| {
                (path == "/" && !iv.shell_sent.get()) || (path == iv.page.path && !iv.page_sent.get())
            });
            decision.call((if ours {
                WKNavigationActionPolicy::Allow
            } else {
                WKNavigationActionPolicy::Cancel
            },));
            if !ours {
                (iv.on)(Event::Blocked(at));
            }
        }

        #[unsafe(method(webViewWebContentProcessDidTerminate:))]
        fn ended(&self, _view: &WKWebView) {
            (self.ivars().on)(Event::Crashed);
        }

        #[unsafe(method(webView:didFailProvisionalNavigation:withError:))]
        fn failed(&self, _view: &WKWebView, _nav: Option<&AnyObject>, error: &NSError) {
            tracing::warn!("widget page did not load: {}", error.code());
        }
    }

    unsafe impl WKUIDelegate for Host {
        #[unsafe(method(webView:requestMediaCapturePermissionForOrigin:initiatedByFrame:type:decisionHandler:))]
        fn capture(
            &self,
            _view: &WKWebView,
            _origin: &WKSecurityOrigin,
            _frame: &WKFrameInfo,
            _kind: WKMediaCaptureType,
            decision: &block2::DynBlock<dyn Fn(WKPermissionDecision)>,
        ) {
            decision.call((WKPermissionDecision::Deny,));
        }
    }
);

define_class!(
    // SAFETY: `WKWebView` can be subclassed, and `PageView` does not implement `Drop`.
    #[unsafe(super(WKWebView))]
    #[thread_kind = MainThreadOnly]
    struct PageView;

    impl PageView {
        /// The first click in a window that is not in front already works, as in the rest of the app.
        #[unsafe(method(acceptsFirstMouse:))]
        fn first_mouse(&self, _event: Option<&NSEvent>) -> bool {
            true
        }
    }
);

define_class!(
    // SAFETY: `NSResponder` can be subclassed, and `KeyStop` does not implement `Drop`.
    #[unsafe(super(NSResponder))]
    #[thread_kind = MainThreadOnly]
    #[ivars = Retained<NSUndoManager>]
    struct KeyStop;

    // The chain of responders above a page: what of the keyboard must not come to Rune's view.
    impl KeyStop {
        /// WebKit asks the views above the page for a key that the page did not use, and looks for the answer at the end
        /// of the chain. Rune's view takes each command and says nothing. Then WebKit believes that the key is used, and
        /// Command+A, C, V, X and Z do not come to the menu. So this goes past Rune's view.
        #[unsafe(method(doCommandBySelector:))]
        fn command(&self, command: Sel) {
            // SAFETY: AppKit's live responders, on the main thread.
            unsafe {
                let mut last = self.nextResponder();
                while let Some(next) = last.as_ref().and_then(|l| l.nextResponder()) {
                    last = Some(next);
                }
                if let Some(last) = last {
                    let () = msg_send![&*last, doCommandBySelector: command];
                }
            }
        }

        /// A key that the page did not use ends here, with no sound. In the app, a "1" for a game would open a session.
        /// The app's own Command keys do not come this way (`watch_keys`), and the page tells Escape and Option+W.
        #[unsafe(method(keyDown:))]
        fn key_down(&self, _event: &NSEvent) {}

        /// WebKit puts each change of a text here. Each page has its own list: Command+Z changes no other widget.
        #[unsafe(method_id(undoManager))]
        fn undo_manager(&self) -> Option<Retained<NSUndoManager>> {
            Some(self.ivars().clone())
        }

        /// The menu's Undo and Redo. WebKit's view does not have them, and Rune's view would take them for its own fields.
        #[unsafe(method(undo:))]
        fn undo(&self, _sender: Option<&AnyObject>) {
            if self.ivars().canUndo() {
                self.ivars().undo();
            }
        }

        #[unsafe(method(redo:))]
        fn redo(&self, _sender: Option<&AnyObject>) {
            if self.ivars().canRedo() {
                self.ivars().redo();
            }
        }
    }
);

/// A live page, and who hears its events.
type Live = (objc2::rc::Weak<WKWebView>, Rc<dyn Fn(Event)>);

thread_local! {
    /// The live pages, to know which one has the keyboard.
    static LIVE: RefCell<Vec<Live>> = const { RefCell::new(Vec::new()) };
}

fn closes(key: char, flags: NSEventModifierFlags) -> bool {
    let more = NSEventModifierFlags::Shift | NSEventModifierFlags::Option | NSEventModifierFlags::Control;
    key.eq_ignore_ascii_case(&'w') && !flags.intersects(more)
}

/// The keys of the system stay as they are while a page has the keyboard: the app's menu first (quit, hide, and the
/// others that it has), then the window. Command+W does what the red button does.
fn system_key(event: &NSEvent, key: char, flags: NSEventModifierFlags) -> bool {
    let Some(mtm) = MainThreadMarker::new() else { return false };
    let menu = NSApplication::sharedApplication(mtm).mainMenu();
    if menu.is_some_and(|menu| menu.performKeyEquivalent(event)) {
        return true;
    }
    let window = event.window(mtm).filter(|_| closes(key, flags));
    if let Some(window) = &window {
        window.performClose(None);
    }
    window.is_some()
}

/// A Command key that the app itself uses. All others go on to the page and the system.
fn app_key(key: char, flags: NSEventModifierFlags) -> bool {
    !flags.intersects(NSEventModifierFlags::Option | NSEventModifierFlags::Control)
        && crate::keys::APP_COMMANDS.contains(&key.to_ascii_lowercase())
}

/// Who gets a Command key first while a page has the keyboard.
#[derive(Debug, PartialEq, Eq)]
enum First {
    App,
    Page,
    /// The menu, then the window. A key that they do not use goes to the page.
    System,
}

/// The app comes before the menu, as in the rest of the app: the menu has Minimize on Command+M, the app's model picker.
/// The page comes before the Edit menu, so it sees these keys too.
fn first(key: char, flags: NSEventModifierFlags) -> First {
    if app_key(key, flags) {
        First::App
    } else if matches!(key.to_ascii_lowercase(), 'a' | 'c' | 'v' | 'x' | 'z') {
        First::Page
    } else {
        First::System
    }
}

/// Gives the app its shortcuts back while a page has the keyboard.
fn watch_keys() {
    thread_local!(static ON: Cell<bool> = const { Cell::new(false) });
    if ON.replace(true) {
        return;
    }
    let handler = block2::RcBlock::new(|event: NonNull<NSEvent>| -> *mut NSEvent {
        // SAFETY: AppKit gives a live event on the main thread.
        let ev = unsafe { event.as_ref() };
        let flags = ev.modifierFlags();
        let key = ev.charactersIgnoringModifiers().and_then(|s| s.to_string().chars().next());
        if let (true, Some(key)) = (flags.contains(NSEventModifierFlags::Command), key)
            && let Some(focus) = MainThreadMarker::new().and_then(|m| ev.window(m)).and_then(|w| w.firstResponder())
        {
            let on = LIVE.with_borrow(|live| {
                live.iter().find_map(|(view, on)| {
                    let view = view.load()?;
                    let inside = focus.downcast_ref::<NSView>().is_some_and(|f| f.isDescendantOf(&view));
                    inside.then(|| on.clone())
                })
            });
            if let Some(on) = on {
                let used = match first(key, flags) {
                    First::App => {
                        on(Event::Shortcut(key, flags.contains(NSEventModifierFlags::Shift)));
                        true
                    }
                    First::Page => false,
                    First::System => system_key(ev, key, flags),
                };
                if used {
                    return std::ptr::null_mut();
                }
            }
        }
        event.as_ptr()
    });
    // SAFETY: the monitor and its block live as long as the app.
    let monitor = unsafe { NSEvent::addLocalMonitorForEventsMatchingMask_handler(NSEventMask::KeyDown, &handler) };
    std::mem::forget(monitor);
}

/// `WKPreferences.inactiveSchedulingPolicy`, which is there from macOS 14. The app supports 13.5. `false`: it is not there.
fn keep_running(prefs: &NSObject) -> bool {
    let there = prefs.respondsToSelector(objc2::sel!(setInactiveSchedulingPolicy:));
    if there {
        // SAFETY: the object answers this setter, which takes 1 `WKInactiveSchedulingPolicy`.
        let () = unsafe { msg_send![prefs, setInactiveSchedulingPolicy: WKInactiveSchedulingPolicy::None] };
    }
    there
}

/// `WKPreferences._hiddenPageDOMTimerThrottlingEnabled` off. The setter is not in the public headers, so a system can be
/// without it: then nothing happens, and the page has slow timers while it is hidden. `false`: it is not there.
fn keep_hidden_timers(prefs: &NSObject) -> bool {
    let there = prefs.respondsToSelector(objc2::sel!(_setHiddenPageDOMTimerThrottlingEnabled:));
    if there {
        // SAFETY: the object answers this setter, which takes 1 `BOOL` in each WebKit that has it.
        let () = unsafe { msg_send![prefs, _setHiddenPageDOMTimerThrottlingEnabled: false] };
    }
    there
}

/// `WKWebView._isPlayingAudio`, also not in the public headers. `None`: this system does not have it.
fn plays_sound(view: &NSObject) -> Option<bool> {
    // SAFETY: the object answers this getter, which gives a `BOOL` in each WebKit that has it.
    view.respondsToSelector(objc2::sel!(_isPlayingAudio)).then(|| unsafe { msg_send![view, _isPlayingAudio] })
}

/// One running page. It keeps running when it moves to another slot or window.
pub struct WebView {
    view: Retained<WKWebView>,
    /// Between the page and the views above it. A responder does not keep its next one.
    keys: Retained<KeyStop>,
    world: Retained<WKContentWorld>,
    _host: Retained<Host>,
}

impl WebView {
    /// `None` off the main thread.
    pub fn new(page: Page, on: impl Fn(Event) + 'static) -> Option<Self> {
        let mtm = MainThreadMarker::new()?;
        watch_keys();
        let on: Rc<dyn Fn(Event)> = Rc::new(on);
        let host = Host::alloc(mtm).set_ivars(Ivars {
            page,
            shell_sent: Cell::new(false),
            page_sent: Cell::new(false),
            on: on.clone(),
        });
        // SAFETY: `NSObject`'s `init`.
        let host: Retained<Host> = unsafe { msg_send![super(host), init] };
        // SAFETY: documented WebKit calls on the main thread, with live objects.
        unsafe {
            let world = WKContentWorld::worldWithName(ns_string!("pocket"), mtm);
            let config = WKWebViewConfiguration::new(mtm);
            config.setWebsiteDataStore(&WKWebsiteDataStore::nonPersistentDataStore(mtm));
            config.setURLSchemeHandler_forURLScheme(
                Some(ProtocolObject::from_ref(&*host)),
                &NSString::from_str(SCHEME),
            );
            let prefs = config.preferences();
            prefs.setTabFocusesLinks(true);
            prefs.setJavaScriptCanOpenWindowsAutomatically(false);
            // A widget that is folded or in the back keeps its timers.
            if !keep_running(&prefs) {
                tracing::info!("this system has no setting for a hidden widget: it can pause (macOS 13)");
            }
            // WebKit slows the timers of a page out of view to 1 each second: folded music would stop and start.
            // The web app's folded widgets keep their speed too.
            if !keep_hidden_timers(&prefs) {
                tracing::info!("this system has no setting for the timers of a hidden widget: they are slow");
            }
            // No sound starts by itself, also after a start of the app: it needs a click in the page.
            config.setMediaTypesRequiringUserActionForPlayback(WKAudiovisualMediaTypes::All);
            let content = config.userContentController();
            content.addScriptMessageHandler_contentWorld_name(
                ProtocolObject::from_ref(&*host),
                &world,
                ns_string!("pocket"),
            );
            for script in [HOST_SCRIPT, FRAME_SCRIPT] {
                content.addUserScript(&WKUserScript::initWithSource_injectionTime_forMainFrameOnly_inContentWorld(
                    WKUserScript::alloc(mtm),
                    &NSString::from_str(script),
                    WKUserScriptInjectionTime::AtDocumentStart,
                    false,
                    &world,
                ));
            }
            let view = PageView::alloc(mtm).set_ivars(());
            // The size of a page that starts folded.
            let zero = objc2_foundation::NSRect::new(NSPoint::ZERO, NSSize::new(340.0, 390.0));
            // SAFETY: `WKWebView`'s own `init`.
            let view: Retained<PageView> = msg_send![super(view), initWithFrame: zero, configuration: &*config];
            let view = view.into_super();
            view.setNavigationDelegate(Some(ProtocolObject::from_ref(&*host)));
            view.setUIDelegate(Some(ProtocolObject::from_ref(&*host)));
            view.setAllowsBackForwardNavigationGestures(false);
            view.setAllowsLinkPreview(false);
            view.setInspectable(false);
            let url = NSURL::URLWithString(&NSString::from_str(&format!("{SCHEME}://page/")))?;
            view.loadRequest(&NSURLRequest::requestWithURL(&url));
            LIVE.with_borrow_mut(|live| live.push((objc2::rc::Weak::from_retained(&view), on)));
            let keys: Retained<KeyStop> = msg_send![super(KeyStop::alloc(mtm).set_ivars(NSUndoManager::new(mtm))), init];
            Some(Self { view, keys, world, _host: host })
        }
    }

    /// The size of the page, in points.
    pub fn size(&self) -> (f64, f64) {
        let size = self.view.bounds().size;
        (size.width, size.height)
    }

    /// The page's `prefers-color-scheme` follows the app's theme, not the system's.
    pub fn set_dark(&self, dark: bool) {
        // SAFETY: AppKit's constant names.
        let name = unsafe { if dark { NSAppearanceNameDarkAqua } else { NSAppearanceNameAqua } };
        self.view.setAppearance(NSAppearance::appearanceNamed(name).as_deref());
    }

    /// Puts the page in `slot`. It leaves the slot where it was, with no new load.
    pub fn attach(&self, slot: &NativeView) -> bool {
        let Ok(handle) = slot.window_handle() else { return false };
        let RawWindowHandle::AppKit(raw) = handle.as_raw() else { return false };
        // SAFETY: the slot owns this live `NSView`, on the main thread.
        let host = unsafe { raw.ns_view.cast::<NSView>().as_ref() };
        self.view.setFrame(host.bounds());
        host.addSubview(&self.view);
        // SAFETY: `host` lives as long as the page is in it, and `keys` as long as the page.
        unsafe {
            self.keys.setNextResponder(Some(host));
            self.view.setNextResponder(Some(&self.keys));
        }
        true
    }

    /// Command+M in an own window.
    pub fn minimize_window(&self) {
        if let Some(window) = self.view.window() {
            window.performMiniaturize(None);
        }
    }

    /// Whether the page makes a sound now. `None`: the system does not say it.
    pub fn plays(&self) -> Option<bool> {
        plays_sound(&self.view)
    }

    /// Sends a bridge message (JSON) to the page.
    pub fn reply(&self, json: &str) {
        self.run_in(json, &self.world);
    }

    fn run_in(&self, json: &str, world: &WKContentWorld) {
        let text = NSString::from_str(json);
        let args = NSDictionary::from_slices(&[ns_string!("text")], &[text.as_ref() as &AnyObject]);
        // SAFETY: the script is a constant; the message is an argument, not source text.
        unsafe {
            self.view.callAsyncJavaScript_arguments_inFrame_inContentWorld_completionHandler(
                ns_string!("pocketReply(text)"),
                Some(&args),
                None,
                world,
                None,
            );
        }
    }
}

impl Drop for WebView {
    fn drop(&mut self) {
        // SAFETY: main-thread WebKit calls; the content controller keeps the handler alive until now.
        unsafe {
            self.view.stopLoading();
            let content = self.view.configuration().userContentController();
            content.removeAllScriptMessageHandlers();
            content.removeAllUserScripts();
        }
        self.view.removeFromSuperview();
        // SAFETY: `keys` goes away now.
        unsafe { self.view.setNextResponder(None) };
        let gone: *const WKWebView = &*self.view;
        LIVE.with_borrow_mut(|live| live.retain(|(v, _)| v.load().is_some_and(|v| !std::ptr::eq(&*v, gone))));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    define_class!(
        // SAFETY: `NSObject` has no subclassing requirements, and `NewSystem` does not implement `Drop`.
        #[unsafe(super(NSObject))]
        #[ivars = Cell<Option<bool>>]
        struct NewSystem;

        impl NewSystem {
            #[unsafe(method(_setHiddenPageDOMTimerThrottlingEnabled:))]
            fn set(&self, on: bool) {
                self.ivars().set(Some(on));
            }

            #[unsafe(method(setInactiveSchedulingPolicy:))]
            fn policy(&self, policy: WKInactiveSchedulingPolicy) {
                assert_eq!(policy, WKInactiveSchedulingPolicy::None);
            }

            #[unsafe(method(_isPlayingAudio))]
            fn plays(&self) -> bool {
                true
            }
        }
    );

    define_class!(
        // SAFETY: `NSResponder` can be subclassed, and `Heard` does not implement `Drop`.
        #[unsafe(super(NSResponder))]
        #[thread_kind = MainThreadOnly]
        #[ivars = Cell<usize>]
        struct Heard;

        impl Heard {
            #[unsafe(method(doCommandBySelector:))]
            fn command(&self, _command: Sel) {
                self.ivars().set(self.ivars().get() + 1);
            }

            #[unsafe(method(keyDown:))]
            fn key_down(&self, _event: &NSEvent) {
                self.ivars().set(self.ivars().get() + 1);
            }
        }
    );

    #[test]
    fn a_command_goes_past_the_app_to_the_end_of_the_chain() {
        // SAFETY: the test uses its own responders, with no view and no window.
        let mtm = unsafe { MainThreadMarker::new_unchecked() };
        let new = || -> Retained<Heard> { unsafe { msg_send![super(Heard::alloc(mtm).set_ivars(Cell::new(0))), init] } };
        let (app, end) = (new(), new());
        let keys: Retained<KeyStop> = unsafe { msg_send![super(KeyStop::alloc(mtm).set_ivars(NSUndoManager::new(mtm))), init] };
        unsafe {
            keys.setNextResponder(Some(&app));
            app.setNextResponder(Some(&end));
            let () = msg_send![&*keys, doCommandBySelector: objc2::sel!(noop:)];
        }
        assert_eq!((app.ivars().get(), end.ivars().get()), (0, 1));
        // Undo belongs to the page.
        let undo: Option<Retained<NSUndoManager>> = unsafe { msg_send![&*keys, undoManager] };
        assert!(undo.is_some_and(|u| std::ptr::eq(&*u, &**keys.ivars())));
        assert!([objc2::sel!(undo:), objc2::sel!(redo:)].iter().all(|s| keys.respondsToSelector(*s)));
    }

    #[test]
    fn the_app_takes_only_its_own_keys_from_a_page() {
        let command = NSEventModifierFlags::Command;
        assert!(closes('w', command) && closes('W', command | NSEventModifierFlags::CapsLock));
        assert!(!closes('w', command | NSEventModifierFlags::Shift));
        assert!(!['m', ',', 'k'].iter().any(|key| closes(*key, command)));
        assert!(['k', 'K', 'm', 'n', '/'].iter().all(|key| app_key(*key, command)));
        // Quit, close, hide, settings, the text keys, Return, and an arrow.
        assert!(!['q', 'w', 'h', ',', 'a', 'c', 'v', 'x', 'z', 's', '\r', '\u{f700}'].iter().any(|key| app_key(*key, command)));
        assert!(!app_key('k', command | NSEventModifierFlags::Option));
        // The order. The menu has Minimize on Command+M, and the Edit keys.
        let all = |keys: &[char], who: First| keys.iter().all(|key| first(*key, command) == who);
        assert!(all(&crate::keys::APP_COMMANDS, First::App) && all(&['M'], First::App));
        assert!(all(&['a', 'c', 'v', 'x', 'z', 'Z'], First::Page));
        assert!(all(&['q', 'w', 'h', ',', 's', '\r'], First::System));
        assert_eq!(first('h', command | NSEventModifierFlags::Option), First::System);
    }

    #[test]
    fn a_system_without_the_newer_or_private_settings_goes_on() {
        let old = NSObject::new();
        assert!(!keep_running(&old) && !keep_hidden_timers(&old));
        assert_eq!(plays_sound(&old), None);
        let new = NewSystem::alloc().set_ivars(Cell::new(None));
        // SAFETY: `NSObject`'s `init`.
        let new: Retained<NewSystem> = unsafe { msg_send![super(new), init] };
        assert!(keep_running(&new) && keep_hidden_timers(&new));
        assert_eq!((new.ivars().get(), plays_sound(&new)), (Some(false), Some(true)));
    }
}
