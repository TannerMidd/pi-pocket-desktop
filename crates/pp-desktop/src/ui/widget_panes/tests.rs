//! The layout of the docks, and moves with the pointer. No window and no web view.

use super::*;
use rune::{Env, Runtime};

struct App(Runtime<DesktopState>, (f32, f32));

impl App {
    fn new(size: (f32, f32), tiled: bool) -> Self {
        let mut st = DesktopState::new_with_demo(None, None, true);
        st.apply_scene("chat");
        st.app.tiling = tiled;
        st.app.inspector = pp_state::InspectorTab::None;
        let mut app = Self(Runtime::new(st, crate::ui::render_root, size, Env::new(true, 1.0)), (0.0, 0.0));
        app.settle();
        app
    }

    fn settle(&mut self) {
        for _ in 0..6 {
            self.0.frame(0.25);
        }
    }

    fn open(&mut self, id: &str, place: Place) {
        let id = id.to_owned();
        self.0.update(move |st, tx| {
            st.open_pane(id.clone(), None);
            st.place_pane(&id, place, tx);
        });
        self.settle();
    }

    fn rect(&self, key: &str) -> Option<Rect> {
        let e = self.0.elements().into_iter().find(|e| !e.exiting && e.key.as_deref() == Some(key))?;
        Some(Rect::new(e.rect[0], e.rect[1], e.rect[2], e.rect[3]))
    }

    fn at(&self, key: &str) -> Rect {
        self.rect(key).unwrap_or_else(|| panic!("missing {key}"))
    }

    fn down(&mut self, x: f32, y: f32) {
        self.0.pointer_down(x, y);
        self.1 = (x, y);
    }

    fn to(&mut self, x: f32, y: f32) {
        self.0.pointer_move(x, y);
        self.1 = (x, y);
    }

    fn up(&mut self) {
        self.0.pointer_up(self.1.0, self.1.1);
    }

    fn drag(&mut self, key: &str, steps: &[(f32, f32)], end: bool) {
        let from = self.at(key);
        self.down(from.x + 20.0, from.y + 15.0);
        for (x, y) in steps {
            self.to(*x, *y);
            self.0.frame(0.016);
        }
        if end {
            self.up();
            self.settle();
        }
    }

    fn place(&self, id: &str) -> Place {
        self.0.state.panes.list.iter().find(|p| p.id == id).map(|p| p.place).expect("a pane")
    }
}

fn apart(a: Rect, b: Rect) -> bool {
    a.right() <= b.x + 0.5 || b.right() <= a.x + 0.5 || a.bottom() <= b.y + 0.5 || b.bottom() <= a.y + 0.5
}

#[test]
fn each_dock_has_its_own_room_beside_the_chat() {
    for tiled in [true, false] {
        for folded in [false, true] {
            let mut app = App::new((1700.0, 1000.0), tiled);
            app.0.update(move |st, _| st.app.sidebar_folded = folded);
            app.settle();
            let alone = app.at("main-pane");
            let docks = [("l", Place::Left), ("r", Place::Right), ("b", Place::Bottom), ("s", Place::Sidebar)];
            for (id, place) in docks {
                app.open(id, place);
            }
            let case = format!("tiled {tiled}, folded {folded}");
            let chat = app.at("main-pane");
            let gap = if tiled { 6.0 } else { 0.0 };
            let (l, r, b) = (app.at("pane-box-l"), app.at("pane-box-r"), app.at("pane-box-b"));
            assert!((l.x - alone.x).abs() < 0.6, "{case}: {l:?} {alone:?}");
            assert!((r.right() - alone.right()).abs() < 0.6, "{case}: {r:?} {alone:?}");
            assert!((chat.x - l.right() - gap).abs() < 0.6, "{case}: {chat:?} {l:?}");
            assert!((r.x - chat.right() - gap).abs() < 0.6, "{case}: {chat:?} {r:?}");
            assert!((b.y - chat.bottom() - gap).abs() < 0.6, "{case}: {chat:?} {b:?}");
            assert!((b.x - chat.x).abs() < 0.6 && (b.w - chat.w).abs() < 0.6, "{case}: {chat:?} {b:?}");
            assert!((b.bottom() - alone.bottom()).abs() < 0.6, "{case}: {b:?} {alone:?}");
            assert!(chat.w >= 419.5 && chat.h >= 319.5, "{case}: {chat:?}");
            assert_eq!(app.rect("pane-box-s").is_some(), !folded, "{case}");
            assert_eq!(app.rect("pane-pill-s").is_some(), folded, "{case}");
            if !folded {
                let (s, nav, list) = (app.at("pane-box-s"), app.at("nav-window"), app.at("sidebar-panel"));
                assert!(s.x >= nav.x && s.right() <= nav.right() + 0.5 && s.bottom() <= nav.bottom() + 0.5);
                assert!((list.bottom() - s.y).abs() < 1.6, "{case}: {list:?} {s:?}");
                assert!(apart(s, chat));
            }
        }
    }
}

#[test]
fn a_small_window_shows_pills_above_the_message_box_and_the_docks_come_back() {
    let mut app = App::new((1000.0, 700.0), true);
    app.open("r", Place::Right);
    app.open("b", Place::Bottom);
    assert!(app.rect("pane-box-r").is_none());
    let (pill, card, talk) = (app.at("pane-pill-r"), app.at("composer-card"), app.at("single-transcript-col"));
    assert!(pill.h == 32.0 && apart(pill, card) && apart(pill, talk), "{pill:?} {card:?} {talk:?}");
    assert!(pill.right() <= card.right() + 0.5);
    app.0.set_viewport((1700.0, 1000.0), 1.0);
    app.settle();
    assert!(app.rect("pane-pill-r").is_none());
    assert!(app.rect("pane-box-r").is_some() && app.rect("pane-box-b").is_some());
}

#[test]
fn two_widgets_in_a_dock_are_tabs() {
    let mut app = App::new((1700.0, 1000.0), true);
    app.open("a", Place::Right);
    app.open("b", Place::Right);
    assert!(app.rect("pane-box-a").is_none() && app.rect("pane-box-b").is_some());
    let (tab, front) = (app.at("pane-tab-a"), app.at("pane-bar-b"));
    assert!(tab.x >= front.x && tab.right() < front.right() && tab.y == front.y);
    app.0.click("pane-tab-a");
    app.settle();
    assert!(app.rect("pane-box-a").is_some() && app.rect("pane-tab-b").is_some());
    // The names of 4 tabs stay apart.
    app.open("c", Place::Right);
    app.open("d", Place::Right);
    let names: Vec<Rect> = ["a", "b", "c"].iter().map(|id| app.at(&format!("pane-tab-{id}"))).collect();
    assert!(names.windows(2).all(|pair| pair[0].right() <= pair[1].x), "{names:?}");
    app.0.click("pane-tab-a");
    app.settle();
    // A drag of the tab behind takes only that widget out.
    app.drag("pane-tab-b", &[(1000.0, 400.0), (900.0, 400.0)], true);
    assert_eq!((app.place("a"), app.place("b")), (Place::Right, Place::Float));
}

#[test]
fn a_drag_shows_the_place_and_docks_there() {
    let mut app = App::new((1700.0, 1000.0), true);
    app.open("a", Place::Right);
    let alone = app.at("main-pane");
    let docks = [
        ((alone.x + 20.0, 400.0), Place::Left),
        ((1000.0, 980.0), Place::Bottom),
        ((200.0, 500.0), Place::Sidebar),
        ((1680.0, 400.0), Place::Right),
        ((1000.0, 400.0), Place::Float),
    ];
    for (to, place) in docks {
        app.drag("pane-bar-a", &[(1000.0, 300.0), to], false);
        assert_eq!(app.0.state.panes.held.as_ref().and_then(|h| h.dock), Some(place).filter(|p| p.is_dock()));
        app.settle();
        let here = if place.is_dock() { app.at(&format!("pane-place-{}", place.key())) } else { Rect::default() };
        app.up();
        app.settle();
        assert_eq!(app.place("a"), place);
        let now = app.at("pane-box-a");
        if place.is_dock() {
            assert!((here.x - now.x).abs() < 1.6 && (here.w - now.w).abs() < 1.6 && (here.h - now.h).abs() < 1.6, "{place:?} {here:?} {now:?}");
        }
        assert!(app.rect("pane-place-left").is_none());
    }
}

#[test]
fn a_float_changes_its_size_at_each_edge_and_a_dock_at_its_own() {
    let mut app = App::new((1700.0, 1000.0), true);
    app.open("a", Place::Float);
    app.drag("pane-bar-a", &[(900.0, 300.0), (900.0, 310.0)], true);
    let from = app.at("pane-box-a");
    let grip = app.at("pane-grip-w-a");
    app.down(grip.x + 4.0, grip.y + 60.0);
    app.to(grip.x - 56.0, grip.y + 60.0);
    app.up();
    app.settle();
    let wide = app.at("pane-box-a");
    assert!((wide.w - from.w - 60.0).abs() < 1.1 && (wide.right() - from.right()).abs() < 1.1, "{from:?} {wide:?}");
    app.open("a", Place::Bottom);
    let edge = app.at("pane-edge-bottom");
    let high = app.at("pane-box-a").h;
    app.down(edge.x + 300.0, edge.y + 4.0);
    app.to(edge.x + 300.0, edge.y - 46.0);
    app.up();
    app.settle();
    assert!((app.at("pane-box-a").h - high - 50.0).abs() < 1.1);
}

#[test]
fn widget_menu_adds_and_removes_the_saved_widget() {
    let mut app = App::new((1400.0, 940.0), false);
    app.open("thg_a", Place::Float);
    app.0.update(|st, _| {
        let pane = st.pane_mut("thg_a").unwrap();
        pane.name = "Timer".into();
        pane.version = 1;
    });
    for on in [true, false] {
        app.0.click("pane-menu-thg_a");
        app.settle();
        app.0.click("pane-favorite-thg_a");
        app.settle();
        assert_eq!(app.0.state.widget_index.favorite("thg_a"), on);
        if on {
            assert_eq!(app.0.state.widget_index.bookmarks.favorites[0].name, "Timer");
        }
    }
}

#[test]
fn widget_change_with_pi_adds_a_reviewable_draft_without_the_pages_title() {
    let mut app = App::new((1400.0, 940.0), false);
    app.open("thg_a", Place::Float);
    app.0.update(|st, _| {
        st.pane_mut("thg_a").unwrap().name = "untrusted".into();
        st.composer_edit.replace_text("My draft");
    });
    app.0.click("pane-menu-thg_a");
    app.settle();
    app.0.click("pane-change-thg_a");
    app.settle();
    assert_eq!(app.0.state.composer_edit.text, "My draft\n\nChange the [widget](/?widget=thg_a): ");
}

#[test]
fn keys_open_the_menu_fold_and_move() {
    let mut app = App::new((1700.0, 1000.0), true);
    app.open("a", Place::Float);
    let key = |key: Key| KeyEvent { key, mods: rune::Mods::default() };
    let from = app.at("pane-box-a");
    app.0.update(|st, tx| {
        let up = KeyEvent { key: Key::Up, mods: rune::Mods::default() };
        assert!(bar_key(st, "a", &up, tx));
    });
    app.settle();
    assert_eq!(app.at("pane-box-a").y, from.y - 16.0);
    app.0.update(move |st, tx| assert!(bar_key(st, "a", &key(Key::Enter), tx)));
    app.settle();
    for place in ["left", "right", "bottom", "sidebar", "float", "window"] {
        assert!(app.rect(&format!("pane-{place}-a")).is_some(), "{place}");
    }
    let focused = |app: &App| app.0.elements().into_iter().find(|e| e.focused).and_then(|e| e.key).unwrap_or_default().to_string();
    assert_eq!(focused(&app), "pane-left-a");
    app.0.key(key(Key::Right));
    app.settle();
    assert_eq!(focused(&app), "pane-right-a");
    app.0.key(key(Key::Escape));
    app.settle();
    assert!(app.rect("pane-menu").is_none());
    assert_eq!(focused(&app), "pane-bar-a");
    app.0.key(key(Key::Enter));
    app.settle();
    app.0.click("pane-sidebar-a");
    app.settle();
    assert_eq!(app.place("a"), Place::Sidebar);
    app.0.update(move |st, tx| assert!(bar_key(st, "a", &key(Key::Text("f".into())), tx)));
    app.settle();
    app.0.click("pane-pill-a");
    app.settle();
    assert!(app.rect("pane-box-a").is_some());
}

#[test]
fn a_pill_can_go_to_a_place_with_the_pointer() {
    let mut app = App::new((1700.0, 1000.0), true);
    app.open("a", Place::Right);
    app.open("b", Place::Bottom);
    for (to, place) in [((1000.0, 980.0), Place::Bottom), ((1000.0, 300.0), Place::Float), ((1690.0, 300.0), Place::Right)] {
        app.0.update(|st, tx| st.fold_pane("a", true, tx));
        app.settle();
        app.drag("pane-pill-a", &[(1200.0, 500.0), to], false);
        assert!(app.0.state.panes.held.as_ref().is_some_and(|h| h.moved), "{place:?}");
        app.settle();
        app.up();
        app.settle();
        assert_eq!(app.place("a"), place);
        assert!(app.rect("pane-pill-a").is_none() && app.rect("pane-box-a").is_some(), "{place:?}");
    }
    app.0.update(|st, tx| st.fold_pane("a", true, tx));
    app.settle();
    app.drag("pane-pill-a", &[(1200.0, 500.0), (1800.0, 500.0)], true);
    assert_eq!(app.place("a"), Place::Window);
}

#[test]
fn a_pill_of_a_dock_without_room_can_go_to_a_place_too() {
    let mut app = App::new((1100.0, 800.0), true);
    app.open("a", Place::Right);
    app.drag("pane-pill-a", &[(900.0, 400.0), (800.0, 300.0)], true);
    assert_eq!(app.place("a"), Place::Float);
}

#[test]
fn widgets_come_back_after_a_start_and_the_message_box_keeps_the_keyboard() {
    let mut app = App::new((1700.0, 1000.0), true);
    app.0.update(|_, tx| tx.focus("composer-card-inner", false));
    app.settle();
    let focused = |app: &App| app.0.elements().into_iter().find(|e| e.focused).and_then(|e| e.key).unwrap_or_default().to_string();
    let before = focused(&app);
    assert!(!before.is_empty());
    let kept: pp_state::KeptWidgets = serde_json::from_value(json!({
        "widgets": [
            {"id": "a", "name": "Desk", "place": "bottom"},
            {"id": "b", "name": "Notes", "place": "right", "folded": true},
            {"id": "c", "name": "Far", "place": "float", "float": {"x": "left", "dx": 9000, "y": "top", "dy": 9000, "w": 400, "h": 300}},
        ],
        "docks": {"bottom": {"size": 300, "active": "a"}},
    }))
    .expect("a layout");
    app.0.update(move |st, _| st.restore_widgets(kept));
    app.settle();
    assert_eq!(app.at("pane-box-a").h.round(), 300.0);
    assert!(app.rect("pane-pill-b").is_some() && app.rect("pane-box-b").is_none());
    let far = app.at("pane-box-c");
    assert!(far.right() <= 1700.0 && far.bottom() <= 1000.0 && far.w == 400.0, "{far:?}");
    assert_eq!(focused(&app), before);
}

#[test]
fn a_question_about_alerts_and_a_kept_text_show_above_the_page() {
    let mut app = App::new((1700.0, 1000.0), true);
    app.open("a", Place::Right);
    app.0.update(|st, _| {
        let pane = st.pane_mut("a").expect("a pane");
        pane.asks_alert = true;
        pane.live = true;
        pane.keep_aside("my text");
    });
    app.settle();
    let (ask, back, page) = (app.at("pane-alert-yes-a"), app.at("pane-text-back-a"), app.at("pane-page-a"));
    assert!(ask.bottom() <= back.y && back.bottom() <= page.y);
    app.0.click("pane-alert-yes-a");
    app.settle();
    assert!(app.rect("pane-alert-yes-a").is_none());
    assert_eq!(app.0.state.panes.alerts.get("a"), Some(&true));
    app.0.click("pane-menu-a");
    app.settle();
    app.0.click("pane-alerts-a");
    app.settle();
    assert_eq!(app.0.state.panes.alerts.get("a"), Some(&false));
}

#[test]
fn a_pill_without_room_in_its_dock_opens_as_a_float_for_now() {
    let mut app = App::new((1000.0, 560.0), true);
    app.open("r", Place::Right);
    app.open("b", Place::Bottom);
    app.0.click("pane-pill-r");
    app.settle();
    let float = app.at("pane-box-r");
    assert!(app.rect("pane-pill-r").is_none() && float.right() <= 1000.0 && float.bottom() <= 560.0);
    assert_eq!(app.place("r"), Place::Right);
    // 1 at a time.
    app.0.click("pane-pill-b");
    app.settle();
    assert!(app.rect("pane-box-b").is_some() && app.rect("pane-box-r").is_none() && app.rect("pane-pill-r").is_some());
    app.0.update(|st, tx| st.fold_pane("b", true, tx));
    app.settle();
    let kept = |app: &App| app.0.state.kept_widgets().widgets.iter().map(|w| (w.place.clone(), w.folded)).collect::<Vec<_>>();
    assert!(app.rect("pane-pill-b").is_some());
    assert_eq!(kept(&app), [("right".to_owned(), false), ("bottom".to_owned(), false)]);
    // With room, it is in its dock again, and stays a dock after that.
    app.0.click("pane-pill-r");
    app.settle();
    app.0.set_viewport((1700.0, 1000.0), 1.0);
    app.settle();
    app.0.update(|st, tx| {
        st.tick_panes(9.0, tx);
    });
    let dock = app.at("pane-box-r");
    assert!(dock.right() > 1680.0 && dock.h > 600.0, "{dock:?}");
    app.0.set_viewport((1000.0, 560.0), 1.0);
    app.settle();
    assert!(app.rect("pane-box-r").is_none() && app.rect("pane-pill-r").is_some());
}

#[test]
fn a_new_version_has_1_quiet_line_with_a_button() {
    let mut app = App::new((1700.0, 1000.0), true);
    app.open("a", Place::Right);
    app.0.update(|st, _| st.pane_mut("a").expect("a pane").offer = true);
    app.settle();
    assert!(app.at("pane-version-a").bottom() <= app.at("pane-page-a").y);
}

#[test]
fn the_question_before_a_quit_names_the_widget() {
    let mut app = App::new((1000.0, 700.0), true);
    app.open("a", Place::Right);
    let ask = |app: &mut App| {
        app.0.update(|st, tx| {
            st.pane_mut("a").expect("a pane").keep_text("my text");
            assert_eq!(st.ask_quit(rune::QuitReason::User, tx), rune::QuitResponse::Defer);
        });
        app.settle();
    };
    ask(&mut app);
    let texts: Vec<String> = app.0.elements().into_iter().filter_map(|e| e.text.map(|t| t.to_string())).collect();
    assert!(texts.iter().any(|t| t == "“Widget” has text that is not saved. Quit and lose it?"), "{texts:?}");
    let focused = |app: &App| app.0.elements().into_iter().find(|e| e.focused).and_then(|e| e.key).unwrap_or_default().to_string();
    assert_eq!(focused(&app), "widget-quit-cancel");
    app.0.key(KeyEvent { key: Key::Escape, mods: rune::Mods::default() });
    app.settle();
    assert!(app.0.state.panes.quit_ask.is_none() && app.rect("widget-quit-panel").is_none());
    ask(&mut app);
    app.0.click("widget-quit-cancel");
    app.settle();
    assert!(app.0.state.panes.quit_ask.is_none());
    ask(&mut app);
    app.0.click("widget-quit-anyway");
    app.settle();
    app.0.update(|st, tx| assert_eq!(st.ask_quit(rune::QuitReason::User, tx), rune::QuitResponse::Quit));
}

#[test]
fn the_question_before_a_quit_shows_above_each_full_layer() {
    let shows = |open: fn(&mut DesktopState)| {
        let mut app = App::new((1000.0, 700.0), true);
        app.open("a", Place::Right);
        app.0.update(move |st, _| open(st));
        app.settle();
        app.0.update(|st, tx| {
            st.pane_mut("a").expect("a pane").keep_text("my text");
            st.ask_quit(rune::QuitReason::User, tx);
        });
        app.settle();
        let setup = app.0.state.setup_shown();
        app.0.key(KeyEvent { key: Key::Escape, mods: rune::Mods::default() });
        app.settle();
        assert!(app.0.state.panes.quit_ask.is_none() && app.0.state.setup_shown() == setup, "Escape closes only the question");
        app.0.update(|st, tx| {
            st.ask_quit(rune::QuitReason::User, tx);
        });
        app.settle();
        // A layer above it would take the click.
        app.0.click("widget-quit-cancel");
        app.settle();
        assert!(app.0.state.panes.quit_ask.is_none());
        setup
    };
    assert!(shows(|st| {
        st.app.user.role = "owner".into();
        st.setup.open = true;
    }));
    for open in [
        |st: &mut DesktopState| st.app.active_modal = Some(pp_state::ActiveModal::Settings),
        |st: &mut DesktopState| st.app.active_modal = Some(pp_state::ActiveModal::Connect),
        |st: &mut DesktopState| st.app.launcher_open = true,
    ] {
        assert!(!shows(open));
    }
}

#[test]
fn a_load_that_loses_something_asks_in_the_place_of_the_version_line() {
    let mut app = App::new((1700.0, 1000.0), true);
    app.open("a", Place::Right);
    app.0.update(|st, _| {
        let pane = st.pane_mut("a").expect("a pane");
        (pane.offer, pane.asks_loss) = (true, Some(Loss::Load));
    });
    app.settle();
    assert!(app.rect("pane-version-a").is_none() && app.at("pane-load-yes-a").bottom() <= app.at("pane-page-a").y);
    app.0.click("pane-load-no-a");
    app.settle();
    assert!(app.rect("pane-load-no-a").is_none() && app.rect("pane-version-a").is_some());
    app.0.update(|st, _| st.pane_mut("a").expect("a pane").asks_loss = Some(Loss::Close));
    app.settle();
    app.0.click("pane-close-yes-a");
    app.settle();
    assert!(app.rect("pane-page-a").is_none());
}

/// The page cannot show through a frame that fades. Only a real press starts a fade.
#[test]
fn a_widget_shows_its_page_at_once_when_it_opens_and_while_it_moves() {
    let places = [Place::Left, Place::Right, Place::Bottom, Place::Sidebar, Place::Float];
    for tiled in [true, false] {
        for place in places {
            let mut app = App::new((1700.0, 1000.0), tiled);
            app.0.update(|st, _| st.app.motion = pp_state::MotionPref::Full);
            app.open("a", place);
            app.0.update(|st, tx| st.fold_pane("a", true, tx));
            app.settle();
            assert!(app.0.native_views().is_empty());
            let pill = app.at("pane-pill-a");
            app.down(pill.x + 20.0, pill.y + 15.0);
            app.0.frame(0.016);
            app.up();
            for frame in 0..60 {
                app.0.frame(0.016);
                assert_eq!(app.0.native_views().len(), 1, "tiled {tiled}, {place:?}, frame {frame}");
            }
            for to in places {
                app.0.update(move |st, tx| {
                    st.place_pane("a", to, tx);
                    tx.animated();
                });
                for frame in 0..60 {
                    app.0.frame(0.016);
                    assert_eq!(app.0.native_views().len(), 1, "tiled {tiled}, {place:?} to {to:?}, frame {frame}");
                }
            }
        }
    }
}
