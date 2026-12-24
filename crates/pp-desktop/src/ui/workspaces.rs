//! Workspaces on the screen: the mark, the sidebar's title, the line for sessions elsewhere that need the person, the 2
//! menus, and the sheet for New and Edit (web `workspaces.js` and `sheets/workspaces.js`).

use std::collections::{HashMap, HashSet};

use pp_protocol::types::ConversationId;
use pp_state::paths::short_path;
use pp_state::{Priority, RailDestination, Workspace, WorkspaceList, workspace_letter};
use rune::{Align, Color, Cursor, El, HasPopup, Key, KeyEvent, ScrollSpec, Side, TextStyle, Tx, col, el, row, text};
use rune_kit::{Kit, TextInput, headless};

use crate::app_state::DesktopState;
use crate::text_flow::TextFlow;
use crate::theme_kit::{PocketScrollBar, PocketTheme, PocketTokens, color_u32, mix};
use crate::ui::icons;
use crate::ui::overlays::new_session::folder_picker::{
    open_workspace_folder, push_change_folder_modal,
};
use crate::ui::sheets_settings::widgets::{
    kit_focus_ring, kit_focus_ring_inset, sheet_button, sheet_button_tx,
};

const ITEM: TextStyle = TextStyle::new(13.5, 480.0).lh(18.0);
const ITEM_ON: TextStyle = TextStyle::new(13.5, 600.0).lh(18.0);
const PATH_NAME: TextStyle = TextStyle::new(13.5, 550.0).lh(18.0);
const TITLE: TextStyle = TextStyle::new(17.0, 650.0).lh(24.0).tracking(-0.17);
const FIELD_LABEL: TextStyle = TextStyle::new(12.5, 480.0).lh(17.0);
/// From this many on, a list has a search.
const MANY: usize = 11;
const MENU_W: f32 = 302.0;
const MENU_SCROLL: &str = "workspace-menu-scroll";
const TITLE_KEY: &str = "workspace-title";

pub(crate) const WHAT: &str = "A workspace is a name for one or more folders.";

/// The workspaces as the sidebar needs them: nothing while sessions are grouped by folder.
pub(crate) struct WorkspaceView {
    pub(crate) all: WorkspaceList,
    colors: Vec<usize>,
    /// The one that shows; none for all sessions.
    pub(crate) current: Option<Workspace>,
}

impl WorkspaceView {
    pub(crate) fn of(s: &DesktopState) -> Option<Self> {
        s.app.workspaces_on().then(|| {
            let all = s.app.workspace_list();

            Self {
                colors: all.colors(),
                current: s.app.workspace.as_deref().and_then(|id| all.get(id)).cloned(),
                all,
            }
        })
    }

    /// Whether session `id` is in the workspace that shows.
    pub(crate) fn shows(&self, id: ConversationId) -> bool {
        self.current
            .as_ref()
            .is_none_or(|item| self.all.id_of(id) == Some(item.id.as_str()))
    }

    /// The mark of a listed workspace.
    pub(crate) fn mark(&self, s: &DesktopState, item: &Workspace, size: f32, k: &Kit) -> El {
        let at = self.all.list.iter().position(|each| each.id == item.id);
        mark(s, item, at.map_or(0, |at| self.colors[at]), size, k)
    }
}

/// A workspace's mark, in its color: the letter of a name the person gave, or a folder for one that is only a folder.
fn mark(s: &DesktopState, item: &Workspace, color: usize, size: f32, k: &Kit) -> El {
    let t = k.ext::<PocketTokens>();
    let spec = PocketTheme::from_state(s).spec;
    let colors = [spec.blue, spec.green, spec.magenta, spec.cyan, spec.brand, spec.fg_bright];
    let color = color_u32(colors[color % colors.len()]);
    let ink = mix(t.text, color, 0.6);

    mark_tile(size, color.alpha(0.3)).child(if item.named {
        text(workspace_letter(&item.name))
            .font(TextStyle::new(size * 0.58, 650.0).lh(size))
            .color(ink)
    } else {
        icons::svg(&icons::FOLDER, size * 0.62, ink)
    })
}

fn mark_tile(size: f32, fill: Color) -> El {
    el().size(size, size)
        .center()
        .radius(5.0)
        .fill(fill)
        .a11y_hidden()
}

/// The sidebar's title: what it shows, and the way to another workspace.
pub(crate) fn title(s: &DesktopState, view: &WorkspaceView, k: &Kit, t: &PocketTokens) -> El {
    let name = view.current.as_ref().map_or("All sessions", |item| item.name.as_str());
    let body = row()
        .key(TITLE_KEY)
        .h(32.0)
        .px(6.0)
        .gap(8.0)
        .min_w(0.0)
        .shrink()
        .items_center()
        .radius(t.r_row)
        .hover_fill(crate::ui::row_hover(t))
        .help(format!("{name} · Change workspace"))
        .children(view.current.as_ref().map(|item| view.mark(s, item, 20.0, k)))
        .child(
            text(name)
                .font(TITLE)
                .color(t.text)
                .truncate()
                .shrink()
                .min_w(0.0),
        )
        .child(icons::svg(&icons::CHEVRON_DOWN, 14.0, t.muted).a11y_hidden());
    let current = item_key(view.current.as_ref().map(|item| item.id.as_str()));

    headless::Button::new(kit_focus_ring(body.cursor(Cursor::Pointer).hit(), k))
        .label(format!("{name}. Change workspace"))
        .has_popup(HasPopup::Dialog)
        .press_on_return(true)
        .on_press(move |st: &mut DesktopState, tx: &mut Tx| {
            st.open_workspace_switcher();
            tx.scroll_into_view_in(MENU_SCROLL, current.clone());

            if st.app.workspace_list().list.len() < MANY {
                tx.focus(current.clone(), tx.by_keys());
            }
        })
        .build()
}

/// What a workspace hides must still show: a line for the sessions elsewhere that need the person.
pub(crate) fn needs_elsewhere(
    s: &DesktopState,
    view: &WorkspaceView,
    priority: &Priority<'_>,
    k: &Kit,
    t: &PocketTokens,
) -> Option<El> {
    let at = view.current.as_ref()?;
    let waiting: Vec<ConversationId> = s
        .app
        .sessions
        .iter()
        .filter(|session| {
            !session.is_archived()
                && !view.shows(session.id)
                && priority.need_of(session).is_some()
        })
        .map(|session| session.id)
        .collect();
    let first = *waiting.first()?;
    let places: HashSet<&str> = waiting.iter().filter_map(|id| view.all.id_of(*id)).collect();
    let only = (places.len() == 1)
        .then(|| view.all.id_of(first).and_then(|id| view.all.get(id)))
        .flatten()
        .filter(|item| item.id != at.id);
    let place = only.map_or("other workspaces", |item| item.name.as_str());
    let words = if waiting.len() == 1 {
        format!("1 session needs you in {place}")
    } else {
        format!("{} sessions need you in {place}", waiting.len())
    };
    let one = waiting.len() == 1;
    let only = only.map(|item| item.id.clone());

    Some(sheet_button(
        row()
            .key("workspace-elsewhere")
            .w_full()
            .min_h(34.0)
            .px(10.0)
            .gap(9.0)
            .items_center()
            .radius(t.r_row)
            .fill(t.warn.alpha(0.09))
            .hover_fill(t.warn.alpha(0.15))
            .child(t.status_dot(7.0, t.warn).a11y_hidden())
            .child(
                text(words.clone())
                    .font(TextStyle::new(13.0, 480.0).lh(18.0))
                    .color(t.text)
                    .truncate()
                    .grow(1.0)
                    .min_w(0.0),
            )
            .child(icons::svg(&icons::CHEVRON_RIGHT, 13.0, t.muted).a11y_hidden()),
        words,
        false,
        k,
        move |st: &mut DesktopState| {
            if one {
                st.select_session(first);
            } else if only.is_some() {
                st.app.show_workspace(only.clone());
            } else {
                st.open_workspace_switcher();
            }
        },
    ))
}

fn item_key(id: Option<&str>) -> String {
    format!("workspace-item-{}", id.unwrap_or("all"))
}

/// One line of a menu.
fn item(
    key: String,
    label: String,
    on: bool,
    children: Vec<El>,
    k: &Kit,
    t: &PocketTokens,
    on_press: impl Fn(&mut DesktopState) + 'static,
) -> El {
    let body = row()
        .key(key)
        .w_full()
        .h(34.0)
        .px(9.0)
        .gap(10.0)
        .min_w(0.0)
        .items_center()
        .radius(t.r_row)
        .fill(if on { t.brand_soft } else { Color::TRANSPARENT })
        .hover_fill(if on { t.brand_soft } else { k.c.hover })
        .children(children);

    headless::Button::new(kit_focus_ring_inset(body.cursor(Cursor::Pointer).hit(), k))
        .label(label)
        .press_on_return(true)
        .on_press(on_press)
        .build()
}

fn item_name(name: &str, on: bool, t: &PocketTokens) -> El {
    text(name)
        .font(if on { ITEM_ON } else { ITEM })
        .color(t.text)
        .truncate()
        .grow(1.0)
        .min_w(0.0)
}

fn item_icon(icon: &'static rune::Icon, t: &PocketTokens) -> El {
    el().size(18.0, 18.0)
        .center()
        .a11y_hidden()
        .child(icons::svg(icon, 15.0, t.muted))
}

fn none(words: &str, t: &PocketTokens) -> El {
    text(words)
        .font(TextStyle::new(13.0, 460.0).lh(18.0))
        .color(t.muted)
        .padding(9.0)
}

/// A folder's path on one line: a long one gives way before its last part does.
fn path(folder: &str, s: &DesktopState, t: &PocketTokens) -> El {
    let short = short_path(folder, s.app.server_meta.home.as_deref());
    let (head, tail) = match short.rfind('/') {
        Some(at) if at + 1 < short.len() => short.split_at(at + 1),
        _ => ("", short.as_str()),
    };

    row()
        .grow(1.0)
        .min_w(0.0)
        .items_center()
        .help_when_truncated(short.clone())
        .children((!head.is_empty()).then(|| {
            text(head)
                .font(ITEM)
                .color(t.muted)
                .truncate()
                .shrink()
                .min_w(0.0)
        }))
        .child(text(tail).font(PATH_NAME).color(t.text))
}

/// A menu under what opened it. The arrows go through `keys`, and Return picks.
#[allow(clippy::too_many_arguments)]
fn menu(
    label: &str,
    anchor: (String, Side),
    search: Option<El>,
    list: Vec<El>,
    foot: Vec<El>,
    keys: Vec<String>,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let line = || el().w_full().h(1.0).fill(t.hair);

    col()
        .key("workspace-menu")
        .anchored_fit(anchor.0, anchor.1, Align::Start, 6.0)
        .raise()
        .role("dialog")
        .label(label)
        .modal(true, DesktopState::close_workspace_overlay)
        .w(MENU_W)
        .min_h(0.0)
        .radius(t.r_card)
        .fill(t.panel)
        .border(1.0, t.hair_strong)
        .box_shadow(t.overlay_shadow(3.0))
        .on_key(move |_st: &mut DesktopState, ev: &KeyEvent, tx: &mut Tx| {
            if ev.mods.alt || ev.mods.ctrl || ev.mods.cmd || keys.is_empty() {
                return false;
            }

            let at = tx.focused().and_then(|key| keys.iter().position(|each| each == key));
            let last = keys.len() - 1;
            let to = match ev.key {
                Key::Down => at.map_or(0, |at| (at + 1) % keys.len()),
                Key::Up => at.filter(|at| *at > 0).map_or(last, |at| at - 1),
                _ => return false,
            };

            tx.focus(keys[to].clone(), true);
            tx.scroll_into_view_in(MENU_SCROLL, keys[to].clone());
            true
        })
        .children(search.map(|field| col().w_full().child(el().w_full().padding(6.0).child(field)).child(line())))
        .child(
            col()
                .key(MENU_SCROLL)
                .w_full()
                .shrink()
                .min_h(0.0)
                .padding(5.0)
                .scroll(ScrollSpec::default())
                .children(list)
                .pocket_scroll_bar(k),
        )
        .child(line())
        .child(col().w_full().padding(5.0).children(foot))
}

fn find_text(s: &DesktopState) -> String {
    s.surface_text_edits
        .get(DesktopState::WORKSPACE_FIND)
        .map_or(String::new(), |edit| edit.text.trim().to_lowercase())
}

fn find_field(
    s: &DesktopState,
    label: &'static str,
    k: &Kit,
    on_submit: impl Fn(&mut DesktopState, &mut Tx) + 'static,
) -> TextInput {
    let empty = rune::TextEdit::default();
    let edit = s.surface_text_edits.get(DesktopState::WORKSPACE_FIND).unwrap_or(&empty);
    let _ = k;

    TextInput::new(edit)
        .placeholder(label)
        .width(None)
        .on_edit(|st: &mut DesktopState| {
            st.surface_text_edits
                .entry(DesktopState::WORKSPACE_FIND.to_string())
                .or_default()
        })
        .on_submit(on_submit)
}

/// Which workspace shows (web `WorkspaceSwitcher`).
pub(crate) fn push_switcher(overlays: &mut Vec<El>, s: &DesktopState, k: &Kit, t: &PocketTokens) {
    let Some(view) = WorkspaceView::of(s) else {
        return;
    };
    let priority = Priority::new(&s.app);
    // How many sessions of each workspace need the person.
    let mut needs_in: HashMap<&str, usize> = HashMap::new();
    for session in &s.app.sessions {
        if !session.is_archived()
            && priority.need_of(session).is_some()
            && let Some(id) = view.all.id_of(session.id)
        {
            *needs_in.entry(id).or_default() += 1;
        }
    }
    let query = find_text(s);
    let current = view.current.as_ref().map(|item| item.id.as_str());
    let found: Vec<&Workspace> = view
        .all
        .list
        .iter()
        .filter(|item| item.name.to_lowercase().contains(&query))
        .collect();
    let mut keys: Vec<String> = Vec::new();
    let mut list: Vec<El> = Vec::new();

    let mut line = |id: Option<&str>, name: &str, needs: usize, mark: El| {
        let on = id == current;
        let says = if needs == 1 {
            "1 needs you".to_string()
        } else {
            format!("{needs} need you")
        };
        let mut children = vec![mark, item_name(name, on, t)];

        if needs > 0 {
            let badge = el()
                .h(18.0)
                .min_w(18.0)
                .px(5.0)
                        .center()
                .radius(9.0)
                .fill(t.warn)
                .child(
                    text(needs.to_string())
                        .font(TextStyle::new(11.0, 600.0).lh(18.0))
                        .color(t.pane),
                )
                .a11y_hidden();
            // Edit takes its place on hover.
            children.push(if id.is_some() { badge.group_opacity(1.0, 0.0) } else { badge });
        }

        let label = if needs > 0 { format!("{name}, {says}") } else { name.to_string() };
        let label = if on { format!("{label}, shown") } else { label };
        let to = id.map(str::to_string);

        keys.push(item_key(id));

        let button = item(item_key(id), label, on, children, k, t, move |st| {
            st.pick_workspace(to.clone());
        });
        let Some(id) = id.map(str::to_string) else {
            return button;
        };
        let key = format!("workspace-edit-{id}");
        let edit = sheet_button(
            el().key(key.clone())
                .size(28.0, 28.0)
                .center()
                .radius(t.r_row)
                .hover_fill(t.card_raised)
                .group_opacity(0.0, 1.0)
                .group_focus_within(key)
                .help(format!("Edit {name}"))
                .child(icons::svg(&icons::SLIDERS, 14.0, t.muted).a11y_hidden()),
            format!("Edit {name}"),
            false,
            k,
            move |st: &mut DesktopState| st.open_workspace_sheet(Some(&id)),
        );

        row()
            .w_full()
            .hover_group()
            .child(button)
            .child(edit.pin(None, Some(3.0), Some(4.0), None))
    };

    if query.is_empty() {
        let all_mark = mark_tile(18.0, t.muted.alpha(0.16))
            .child(icons::svg(&icons::GRID, 11.0, t.muted));
        list.push(line(None, "All sessions", needs_in.values().sum(), all_mark));
        list.push(el().w_full().py(5.0).px(9.0).child(el().w_full().h(1.0).fill(t.hair)));
    }

    for each in &found {
        let needs = needs_in.get(each.id.as_str()).copied().unwrap_or(0);
        list.push(line(Some(&each.id), &each.name, needs, view.mark(s, each, 18.0, k)));
    }

    if found.is_empty() {
        list.push(none("No workspace has that name.", t));
    }

    let mut foot = vec![item(
        "workspace-new".into(),
        "New workspace".into(),
        false,
        vec![item_icon(&icons::PLUS, t), item_name("New workspace", false, t)],
        k,
        t,
        |st| st.open_workspace_sheet(None),
    )];
    keys.push("workspace-new".into());

    if let Some(at) = view.current.as_ref() {
        let label = format!("Edit {}", at.name);
        let id = at.id.clone();
        foot.push(item(
            "workspace-edit-current".into(),
            label.clone(),
            false,
            vec![item_icon(&icons::SLIDERS, t), item_name(&label, false, t)],
            k,
            t,
            move |st| st.open_workspace_sheet(Some(&id)),
        ));
        keys.push("workspace-edit-current".into());
    }

    let first = found.first().map(|item| item.id.clone()).filter(|_| !query.is_empty());
    let search = (view.all.list.len() >= MANY).then(|| {
        find_field(s, "Find a workspace", k, move |st, _| {
            // The first match, once there is something to match.
            if first.is_some() {
                st.pick_workspace(first.clone());
            }
        })
        .autofocus()
        .build(k)
    });
    let anchor = (TITLE_KEY.to_string(), Side::Bottom);

    overlays.push(menu("Change workspace", anchor, search, list, foot, keys, k, t));
}

/// Where New opens its menu: at the button, or at the rail when the sidebar has none.
fn start_anchor(s: &DesktopState, home: bool) -> (String, Side) {
    if home {
        ("home-act-new".into(), Side::Bottom)
    } else if s.app.sidebar_folded {
        ("rail-folded-new".into(), Side::Right)
    } else if s.app.rail_dest == RailDestination::Sessions {
        ("sidebar-new-session".into(), Side::Bottom)
    } else {
        ("rail-dest-Sessions".into(), Side::Right)
    }
}

/// Where a new session of the workspace `id` starts (web `WorkspaceStart`).
pub(crate) fn push_start(
    overlays: &mut Vec<El>,
    s: &DesktopState,
    id: &str,
    home: bool,
    k: &Kit,
    t: &PocketTokens,
) {
    let Some(view) = WorkspaceView::of(s) else {
        return;
    };
    let Some(at) = view.all.get(id) else {
        return;
    };
    let mut keys: Vec<String> = Vec::new();
    let mut list = vec![
        row()
            .w_full()
            .h(32.0)
            .px(9.0)
            .gap(6.0)
            .min_w(0.0)
            .items_center()
            .child(
                text("New session in")
                    .font(TextStyle::new(12.5, 460.0).lh(17.0))
                    .color(t.muted),
            )
            .child(view.mark(s, at, 18.0, k))
            .child(
                text(&at.name)
                    .font(TextStyle::new(12.5, 600.0).lh(17.0))
                    .color(t.text)
                    .truncate()
                    .shrink()
                    .min_w(0.0),
            ),
    ];

    for folder in &at.folders {
        let key = format!("workspace-start-{folder}");
        let cwd = folder.clone();
        keys.push(key.clone());
        list.push(item(
            key,
            short_path(folder, s.app.server_meta.home.as_deref()),
            false,
            vec![item_icon(&icons::FOLDER, t), path(folder, s, t)],
            k,
            t,
            move |st| {
                st.close_workspace_overlay();
                st.dispatch(pp_state::AppAction::CreateSession {
                    cwd: cwd.clone(),
                    title: None,
                    worktree: false,
                });
            },
        ));
    }

    if at.folders.is_empty() {
        list.push(none("It has no folders yet.", t));
    }

    let first = at.folders.first().cloned();
    let other = "Another folder or a worktree…";
    let foot = vec![item(
        "workspace-start-other".into(),
        other.into(),
        false,
        vec![item_icon(&icons::MORE, t), item_name(other, false, t)],
        k,
        t,
        move |st| st.open_new_session_in(first.clone()),
    )];
    keys.push("workspace-start-other".into());

    let label = format!("New session in {}", at.name);

    overlays.push(menu(&label, start_anchor(s, home), None, list, foot, keys, k, t));
}

fn count_of(count: usize) -> String {
    match count {
        0 => "No sessions".into(),
        1 => "1 session".into(),
        _ => format!("{count} sessions"),
    }
}

/// New and Edit: a name, its folders with check marks, and what comes of it before it is saved (web `WorkspaceSheet`).
pub(crate) fn push_sheet(overlays: &mut Vec<El>, s: &DesktopState, k: &Kit, t: &PocketTokens) {
    let all = s.app.workspace_list();
    let (Some(draft), Some(form)) = (s.workspace_draft.as_deref(), s.workspace_form(&all)) else {
        return;
    };

    if draft.picking {
        push_change_folder_modal(overlays, s, None, k, t);
        return;
    }

    let home = s.app.server_meta.home.as_deref();
    let empty = rune::TextEdit::default();
    let edit = s.surface_text_edits.get(DesktopState::WORKSPACE_NAME).unwrap_or(&empty);
    let name = TextInput::new(edit)
        .placeholder(if form.usual.is_empty() { "Webshop" } else { form.usual.as_str() })
        .label("Name")
        .width(None)
        .height(40.0)
        .autofocus()
        .on_edit(|st: &mut DesktopState| {
            st.surface_text_edits
                .entry(DesktopState::WORKSPACE_NAME.to_string())
                .or_default()
        })
        .on_change(|st: &mut DesktopState, _tx: &mut Tx| {
            // The server's limit.
            if let Some(edit) = st.surface_text_edits.get_mut(DesktopState::WORKSPACE_NAME)
                && edit.text.chars().count() > 60
            {
                let short: String = edit.text.chars().take(60).collect();
                edit.replace_text(&short);
            }
        })
        .on_submit(|st: &mut DesktopState, _tx: &mut Tx| st.save_workspace())
        .build(k)
        .key("workspace-name");
    let label = |words: &str| text(words).font(FIELD_LABEL).color(t.muted);

    let query = find_text(s);
    let mut folders = col()
        .key("workspace-folders")
        .w_full()
        .max_h(288.0)
        .padding(4.0)
        .radius(t.r_control)
        .border(1.0, t.hair)
        .role("group")
        .label("Folders")
        .scroll(ScrollSpec::default());
    let mut shown = 0;

    for folder in &form.rows {
        let short = short_path(folder, home);

        if !short.to_lowercase().contains(&query) {
            continue;
        }

        shown += 1;

        let on = form.folders.contains(folder);
        let other = all.list.iter().find(|each| {
            each.named
                && form.item.as_ref().is_none_or(|item| item.id != each.id)
                && each.folders.contains(folder)
        });
        let moves = other.map(|item| {
            format!("{} {}", if on { "Moves from" } else { "In" }, item.name)
        });
        let check = row()
            .size(15.0, 15.0)
                .center()
            .radius(t.r_row)
            .fill(if on { t.brand_fill } else { t.well })
            .border(1.0, if on { t.brand_fill } else { t.hair_strong })
            .children(on.then(|| icons::svg(&icons::CHECK, 10.0, t.brand_fill_ink).a11y_hidden()));
        let line = row()
            .key(format!("workspace-folder-{folder}"))
            .w_full()
            .min_h(34.0)
            .px(8.0)
            .gap(10.0)
            .items_center()
            .radius(t.r_row)
            .hover_fill(k.c.hover)
            .cursor(Cursor::Pointer)
            .hit()
            .child(check)
            .child(path(folder, s, t))
            .children(moves.as_ref().map(|words| {
                text(words)
                    .font(TextStyle::new(12.0, 460.0).lh(16.0))
                    .color(if on { t.warn } else { t.muted })
                    .truncate()
                    .max_w(200.0)
            }));
        let full = moves.map_or(short.clone(), |words| format!("{short}, {words}"));
        let folder = folder.clone();

        folders = folders.child(
            headless::Checkbox::new(on, kit_focus_ring_inset(line, k))
                .label(full)
                .on_toggle(move |st: &mut DesktopState| st.toggle_workspace_folder(&folder))
                .build()
                .press_on_return(),
        );
    }

    if shown == 0 {
        folders = folders.child(none("No folder matches.", t));
    }

    let mut picks = col().w_full().gap(6.0).child(label("Folders"));

    if form.rows.len() >= MANY {
        picks = picks.child(find_field(s, "Find a folder", k, |_, _| {}).build(k));
    }

    picks = picks.child(folders.pocket_scroll_bar(k));

    if crate::ui::boards::can_steer(s) {
        picks = picks.child(
            row().w_full().child(sheet_button(
                row()
                    .key("workspace-add-folder")
                    .h(32.0)
                    .px(8.0)
                    .gap(8.0)
                    .items_center()
                    .radius(t.r_row)
                    .hover_fill(k.c.hover)
                    .child(icons::svg(&icons::PLUS, 14.0, t.muted).a11y_hidden())
                    .child(text("Another folder…").font(k.ty.ui_medium).color(t.text)),
                "Another folder…",
                false,
                k,
                open_workspace_folder,
            )),
        );
    }

    let mut body = col().w_full().min_w(0.0).px(28.0).py(20.0).gap(16.0);

    if form.item.is_none() {
        body = body.child(
            text(format!("{WHAT} Each folder starts as its own workspace."))
                .font(k.ty.ui)
                .color(t.muted)
                .flow(),
        );
    }

    body = body
        .child(col().w_full().gap(6.0).child(label("Name")).child(name))
        .child(picks);

    if let Some(at) = form.at.filter(|_| all.list.len() > 1) {
        let last = all.list.len() - 1;
        // The list without this one: who is above it at `spot`.
        let above = all
            .list
            .iter()
            .enumerate()
            .filter(|(each, _)| *each != at)
            .map(|(_, item)| item.name.as_str())
            .nth(form.spot.wrapping_sub(1));
        let mut place = row()
            .w_full()
            .gap(4.0)
            .items_center()
            .child(label("Place in the workspace list"))
            .child(el().grow(1.0))
            .child(
                text(above.map_or("First".to_string(), |name| format!("After {name}")))
                    .key("workspace-place-at")
                    .role("status")
                    .font(TextStyle::new(13.0, 480.0).lh(18.0))
                    .color(t.text)
                    .truncate()
                    .shrink()
                    .min_w(0.0)
                    .px(6.0),
            );

        for (step, icon, words, off) in [
            (-1, &icons::ARROW_UP, "Move up", form.spot == 0),
            (1, &icons::ARROW_DOWN, "Move down", form.spot == last),
        ] {
            place = place.child(sheet_button_tx(
                el().key(format!("workspace-{}", if step < 0 { "up" } else { "down" }))
                    .size(28.0, 28.0)
                    .center()
                    .radius(t.r_row)
                    .hover_fill(k.c.hover)
                    .help(words)
                    .child(icons::svg(icon, 15.0, t.muted).a11y_hidden()),
                words,
                off,
                k,
                move |st: &mut DesktopState, _tx: &mut Tx| {
                    let spot = form.spot as isize + step;
                    if let Some(draft) = st.workspace_draft.as_deref_mut() {
                        draft.moved = spot - at as isize;
                    }
                },
            ));
        }

        body = body.child(place);
    }

    let result = if form.folders.is_empty() {
        "Choose at least one folder.".to_string()
    } else if form.taken {
        format!("You already have a workspace named {}.", form.called)
    } else {
        let mut words = count_of(all.row_count(&s.app.sessions, &form.folders));
        let emptied: Vec<&str> = all
            .list
            .iter()
            .filter(|each| {
                each.named
                    && form.item.as_ref().is_none_or(|item| item.id != each.id)
                    && !each.folders.is_empty()
                    && each.folders.iter().all(|folder| form.folders.contains(folder))
            })
            .map(|each| each.name.as_str())
            .collect();

        if !emptied.is_empty() {
            words.push_str(&format!(". {} will be empty.", emptied.join(", ")));
        }

        words
    };
    let save = if form.item.is_some() { "Save" } else { "Create" };
    let foot = row()
        .w_full()
        .px(28.0)
        .py(14.0)
        .gap(12.0)
        .items_center()
        .border_sides([1.0, 0.0, 0.0, 0.0], t.hair)
        .child(
            text(result)
                .key("workspace-result")
                .role("status")
                .font(k.ty.ui)
                .color(t.text)
                .grow(1.0)
                .flow(),
        )
        .child(sheet_button(
            row()
                .key("workspace-save")
                .min_h(38.0)
                .px(16.0)
                .items_center()
                .radius(t.r_control)
                .fill(t.brand_fill)
                .hover_fill(t.brand_fill_hover)
                .press_fill(t.brand_fill_pressed)
                .child(text(save).font(k.ty.ui_medium).color(t.brand_fill_ink)),
            save,
            !form.ready() || draft.busy,
            k,
            DesktopState::save_workspace,
        ));
    let title = if form.item.is_some() { "Edit workspace" } else { "New workspace" };
    let close = crate::ui::modal::close_button(
        "workspace-close",
        "Close",
        k,
        DesktopState::close_workspace_overlay,
    );
    let mut card = col()
        .w_full()
        .min_h(0.0)
        .child(
            row()
                .w_full()
                .pl(28.0)
                .pr(20.0)
                .py(12.0)
                .items_center()
                .border_sides([0.0, 0.0, 1.0, 0.0], t.hair)
                .child(
                    text(title)
                        .font(TextStyle::new(17.0, 600.0).lh(24.0))
                        .color(t.text)
                        .grow(1.0),
                )
                .child(close),
        )
        .child(
            col()
                .key("workspace-scroll")
                .w_full()
                .shrink()
                .min_h(0.0)
                .scroll(ScrollSpec::default())
                .child(body)
                .pocket_scroll_bar(k),
        )
        .child(foot);

    if let Some(item) = form.item.as_ref().filter(|item| item.named) {
        let words = if item.folders.len() > 1 {
            "Your sessions and folders stay. Each folder is its own workspace again."
        } else {
            "Your sessions and folders stay."
        };
        card = card.child(
            row()
                .w_full()
                .px(28.0)
                .py(14.0)
                .gap(12.0)
                .items_center()
                .border_sides([1.0, 0.0, 0.0, 0.0], t.hair)
                .child(text(words).font(FIELD_LABEL).color(t.muted).grow(1.0).flow())
                .child(sheet_button(
                    row()
                        .key("workspace-delete")
                        .min_h(38.0)
                        .px(14.0)
                        .items_center()
                        .radius(t.r_control)
                        .border(1.0, t.hair_strong)
                        .hover_fill(k.c.hover)
                        .child(text("Delete workspace").font(k.ty.ui_medium).color(t.text)),
                    "Delete workspace",
                    draft.busy,
                    k,
                    DesktopState::delete_workspace,
                )),
        );
    }

    crate::ui::overlays::push_modal(
        overlays,
        "workspace",
        560.0,
        760.0,
        false,
        t,
        card,
        DesktopState::close_workspace_overlay,
    );
}

#[cfg(test)]
mod tests {
    use pp_protocol::types::{
        DeletedWorkspace, NamedWorkspace, PersonWorkspaces, SessionListItem, WorkspaceChange,
    };
    use pp_state::{SidebarTab, UiNoticeAction};
    use rune::{Env, Runtime};

    use super::*;
    use crate::app_state::Overlay;
    use crate::text_flow::check::{assert_no_horizontal_overflow, rect_of};
    use crate::worker::BackendCommand;

    fn state() -> DesktopState {
        let mut st = DesktopState::new_with_demo(None, None, true);
        st.apply_scene("home");
        let list = [(1, "/dev/shop"), (2, "/dev/api"), (3, "/dev/garden"), (4, "/dev/garden")];
        let mut sessions: Vec<SessionListItem> = list
            .iter()
            .map(|(id, cwd)| SessionListItem {
                id: *id,
                title: Some(format!("Session {id}")),
                cwd: (*cwd).into(),
                updated_at: 1_000 - *id,
                ..SessionListItem::default()
            })
            .collect();
        // Session 4 works in the garden for session 1.
        sessions[3].linked_from = Some(pp_protocol::types::LinkRef { id: 1 });
        st.app.sessions = sessions;
        st.app.active_session = None;
        st.app.sidebar_tab = SidebarTab::Folders;
        st.app.group_by_workspace = true;
        st.app.set_workspaces(Some(PersonWorkspaces {
            items: vec![NamedWorkspace {
                id: "ws:shop".into(),
                name: "Webshop".into(),
                folders: vec!["/dev/shop".into(), "/dev/api".into()],
            }],
            order: vec![],
        }));
        st
    }

    fn run(st: DesktopState) -> Runtime<DesktopState> {
        let mut rt = Runtime::new(st, crate::ui::render_root, (1280.0, 860.0), Env::new(true, 1.0));
        frames(&mut rt, 0.0);
        rt
    }

    fn frames(rt: &mut Runtime<DesktopState>, from: f64) {
        for step in 0..4 {
            rt.frame(from + f64::from(step) * 0.5);
        }
    }

    fn has(rt: &Runtime<DesktopState>, key: &str) -> bool {
        rt.elements().iter().any(|e| !e.exiting && e.key.as_deref() == Some(key))
    }

    fn says(rt: &Runtime<DesktopState>, words: &str) -> bool {
        rt.elements().iter().any(|e| !e.exiting && e.text.as_deref() == Some(words))
    }

    #[test]
    fn the_sidebar_groups_by_workspace_and_shows_one() {
        let mut rt = run(state());

        assert!(says(&rt, "All sessions") && says(&rt, "Workspaces") && says(&rt, "Webshop"));
        assert!(has(&rt, "sec-workspace-ws:shop") && has(&rt, "sec-workspace-dir:/dev/garden"));
        assert_no_horizontal_overflow(&rt, "sidebar-panel", "workspaces");

        rt.click("only-sec-workspace-dir:/dev/garden");
        frames(&mut rt, 3.0);
        assert_eq!(rt.state.app.workspace.as_deref(), Some("dir:/dev/garden"));
        // One folder needs no tab for folders, and a worker is with its lead.
        assert!(!has(&rt, "sidebar-tab-Folders"));
        assert!(says(&rt, "Session 3") && !says(&rt, "Session 1") && !says(&rt, "Session 4"));

        rt.click(TITLE_KEY);
        frames(&mut rt, 6.0);
        rt.click("workspace-item-ws:shop");
        frames(&mut rt, 9.0);
        assert!(rt.state.overlay.is_none(), "a pick closes the menu");
        assert!(says(&rt, "Session 1") && says(&rt, "Session 2") && !says(&rt, "Session 3"));

        rt.click("sidebar-new-session");
        frames(&mut rt, 12.0);
        let _ = rect_of(&rt, "workspace-start-/dev/shop");
        let _ = rect_of(&rt, "workspace-start-/dev/api");
    }

    #[test]
    fn an_older_server_shows_no_workspaces_and_no_choice() {
        let mut st = state();
        st.app.set_workspaces(None);
        st.app.show_workspace(Some("ws:shop".into()));
        let rt = run(st);

        assert!(!has(&rt, TITLE_KEY) && says(&rt, "Folders") && !says(&rt, "Workspaces"));
        assert!(says(&rt, "Session 1") && says(&rt, "Session 3"));

        for (server, shown) in [(None, false), (Some(PersonWorkspaces::default()), true)] {
            let mut st = state();
            st.app.set_workspaces(server);
            st.app.active_modal = Some(pp_state::ActiveModal::Appearance);
            assert_eq!(has(&run(st), "appearance-group-workspace"), shown);
        }
    }

    #[test]
    fn the_sheet_says_what_a_save_does_before_it_is_saved() {
        let mut st = state();
        st.open_workspace_sheet(None);
        let mut rt = run(st);
        assert!(says(&rt, "Choose at least one folder."));

        rt.click("workspace-folder-/dev/api");
        rt.click("workspace-folder-/dev/shop");
        frames(&mut rt, 3.0);
        assert!(says(&rt, "2 sessions. Webshop will be empty."));
        assert!(says(&rt, "Moves from Webshop"));

        let mut st = state();
        st.open_workspace_sheet(None);
        st.toggle_workspace_folder("/dev/garden");
        st.surface_text_edits
            .insert(DesktopState::WORKSPACE_NAME.into(), rune::TextEdit::new("webshop"));
        let rt = run(st);
        assert!(says(&rt, "You already have a workspace named webshop."));
    }

    #[test]
    fn the_sheet_moves_a_workspace_and_offers_delete_only_for_a_name() {
        let mut st = state();
        st.open_workspace_sheet(Some("ws:shop"));
        let mut rt = run(st);
        assert!(says(&rt, "First") && has(&rt, "workspace-delete"));

        rt.click("workspace-down");
        frames(&mut rt, 3.0);
        assert!(says(&rt, "After garden"));

        let mut st = state();
        st.open_workspace_sheet(Some("dir:/dev/garden"));
        assert!(!has(&run(st), "workspace-delete"), "a folder has no name to delete");
    }

    fn names(items: &[(&str, &str)]) -> PersonWorkspaces {
        PersonWorkspaces {
            items: items
                .iter()
                .map(|(name, folder)| NamedWorkspace {
                    id: format!("ws:{name}"),
                    name: (*name).into(),
                    folders: vec![(*folder).into()],
                })
                .collect(),
            order: vec![],
        }
    }

    /// The state with a worker to send to, and what the sheet's Save sent.
    fn saving(st: &mut DesktopState, id: Option<&str>, folder: &str) -> (String, WorkspaceChange) {
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        st.cmd_tx = Some(tx);
        st.app.demo_mode = false;
        st.open_workspace_sheet(id);
        st.toggle_workspace_folder(folder);
        st.save_workspace();
        std::iter::from_fn(|| rx.try_recv().ok())
            .find_map(|sent| match sent {
                BackendCommand::SaveWorkspace { draft, change } => Some((draft, *change)),
                _ => None,
            })
            .expect("a save")
    }

    #[test]
    fn a_late_answer_does_not_replace_a_newer_list() {
        let mut st = state();
        let (draft, change) = saving(&mut st, None, "/dev/garden");
        let made = |name: &str| NamedWorkspace {
            id: change.id.clone(),
            name: name.into(),
            folders: vec!["/dev/garden".into()],
        };
        let newer = PersonWorkspaces {
            items: vec![made("Renamed on the web")],
            order: vec![],
        };
        let older = PersonWorkspaces {
            items: vec![made("garden")],
            order: vec![],
        };
        st.app.set_workspaces(Some(newer.clone()));
        st.on_workspace_saved(&draft, &change, Ok(older.clone()));

        assert_eq!(st.app.workspaces, Some(newer.clone()));
        assert_eq!(st.app.current_workspace().unwrap().name, "Renamed on the web");
        assert!(st.overlay.is_none() && st.workspace_draft.is_none());

        // The same for a delete.
        st.on_workspace_deleted(
            "Other",
            &[],
            pp_protocol::types::WorkspaceDeleted {
                deleted: Some(DeletedWorkspace {
                    id: "ws:other".into(),
                    name: "Other".into(),
                    folders: vec![],
                    order: vec![],
                }),
                workspaces: older,
            },
        );
        assert_eq!(st.app.workspaces, Some(newer));
    }

    #[test]
    fn an_answer_leaves_a_sheet_that_opened_later() {
        for result in [Ok(names(&[("garden", "/dev/garden")])), Err("No".to_string())] {
            let mut st = state();
            let (draft, change) = saving(&mut st, None, "/dev/garden");
            st.close_workspace_overlay();
            st.open_workspace_sheet(Some("ws:shop"));
            st.toggle_workspace_folder("/dev/garden");
            st.on_workspace_saved(&draft, &change, result);

            assert!(st.overlay == Some(Overlay::Workspace), "the second sheet stays open");
            let edit = st.workspace_draft.as_deref().expect("its draft");
            assert_eq!(edit.add, ["/dev/garden"]);
        }
    }

    #[test]
    fn another_server_leaves_no_draft() {
        let mut st = state();
        st.open_workspace_sheet(None);
        open_workspace_folder(&mut st);
        st.forget_server_scope();
        assert!(st.workspace_draft.is_none());
    }

    #[test]
    fn a_failed_undo_can_be_tried_again() {
        let mut st = state();
        let deleted = Box::new(DeletedWorkspace {
            id: "ws:old".into(),
            name: "Old".into(),
            folders: vec!["/dev/garden".into()],
            order: vec![],
        });
        st.on_workspace_restored(deleted.clone(), Err("No connection.".into()));

        let again = UiNoticeAction::RestoreWorkspace(deleted);
        let notice = st.app.notices.iter().find(|notice| notice.action.as_ref() == Some(&again));
        assert_eq!(notice.expect("the notice").message, "Old is not back. No connection.");
    }

    #[test]
    fn new_session_works_after_the_folder_picker_of_a_sheet() {
        let mut st = state();
        st.open_workspace_sheet(None);
        open_workspace_folder(&mut st);
        st.open_new_session_in(Some("/dev/shop".into()));
        assert!(st.workspace_draft.is_none());
    }
}
