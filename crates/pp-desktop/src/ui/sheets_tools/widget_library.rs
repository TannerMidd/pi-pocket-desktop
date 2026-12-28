use pp_protocol::client::widgets::Request;
use rune::{El, ScrollSpec, Tx, col, row, text};
use rune_kit::{Kit, TextArea, TextInput};

use super::widgets::modal_header;
use crate::app_state::{
    DesktopState,
    widgets::{Expiry, Page, share_url, signed_widget_url, widgets_run_from},
};
use crate::text_flow::TextFlow;
use crate::theme_kit::{PocketScrollBar, PocketTokens};
use crate::ui::icons;
use crate::ui::sheets_settings::widgets::{
    compact_btn, danger_icon_btn, primary_btn, secondary_btn, sheet_button, sheet_button_tx,
};
use crate::worker::cmd_schedules::{TzData, format_date_ymd, format_time_hm, local_datetime};

pub fn render_widgets_modal(s: &DesktopState, k: &Kit) -> El {
    let t = k.ext::<PocketTokens>();
    let w = &s.widgets;
    let mut body = col().w_full().padding(24.).gap(14.);
    if !s.widgets_online() {
        body = body.child(note("Offline. Reconnect to use Widgets.", k, &t));
    } else if let Some(error) = &w.error {
        body = body.child(text(error).font(k.ty.ui).color(t.err).flow());
    }
    if w.pending.is_some() {
        body = body.child(note("Loading widgets…", k, &t));
    } else {
        body = body.child(match w.page {
            Page::Library => library(s, k, &t),
            Page::Create | Page::Edit => editor(s, k, &t),
            _ => detail(s, k, &t),
        });
    }
    col()
        .w_full()
        .min_h(0.)
        .child(modal_header(
            &icons::GRID,
            "All Widgets",
            Some("Reusable HTML across sessions"),
            k,
            &t,
        ))
        .child(
            col()
                .key(format!("widgets-scroll-{:?}", w.page))
                .w_full()
                .h(530.)
                .shrink()
                .min_h(0.)
                .scroll(ScrollSpec::default())
                .child(body)
                .pocket_scroll_bar(k),
        )
}

fn note(value: &str, k: &Kit, t: &PocketTokens) -> El {
    text(value).font(k.ty.ui).color(t.muted).flow()
}

fn actions() -> El {
    row().w_full().items_center().gap(8.).flex_wrap()
}

fn editor(s: &DesktopState, k: &Kit, t: &PocketTokens) -> El {
    let w = &s.widgets;
    let create = w.page == Page::Create;
    col()
        .w_full()
        .gap(10.)
        .child(
            text(if create { "New widget" } else { "Edit widget" })
                .font(k.ty.body_medium)
                .color(t.text),
        )
        .children(create.then(|| {
            TextInput::new(&w.title)
                .label("Title")
                .placeholder("Widget title")
                .width(None)
                .autofocus()
                .on_edit(|st: &mut DesktopState| &mut st.widgets.title)
                .build(k)
                .key("widget-title")
        }))
        .child(actions()
            .child(note("HTML · up to 2 MiB. Do not include secrets.", k, t))
            .children((create && w.html.text.is_empty()).then(|| {
                compact_btn("widget-counter", "Try a counter", k, t, |st| {
                    if st.widgets.page == Page::Create && st.widgets.html.text.is_empty() {
                        if st.widgets.title.text.is_empty() {
                            st.widgets.title.replace_text("Shared counter");
                        }
                        st.widgets.html.replace_text(include_str!("widget_library/counter.html"));
                    }
                })
            })))
        .child(
            TextArea::new(&w.html)
                .label("HTML")
                .placeholder("Paste an HTML document…")
                .width(None)
                .rows(10)
                .max_height(240.)
                .return_inserts_newline(true)
                .on_edit(|st: &mut DesktopState| &mut st.widgets.html)
                .build(k)
                .key("widget-html"),
        )
        .child(
            actions()
                .children(s.widgets_online().then(|| {
                    primary_btn(
                        "widget-save",
                        if create {
                            "Create widget"
                        } else {
                            "Save new version"
                        },
                        k,
                        t,
                        DesktopState::save_widget,
                    )
                }))
                .child(secondary_btn(
                    "widget-cancel",
                    "Cancel",
                    k,
                    t,
                    DesktopState::cancel_widget,
                )),
        )
}
#[cfg(test)]
mod tests;

fn library(s: &DesktopState, k: &Kit, t: &PocketTokens) -> El {
    let w = &s.widgets;
    let can_create = matches!(s.app.user.role.as_str(), "owner" | "guest");
    let mut body = col()
        .w_full()
        .gap(10.)
        .child(
            actions()
                .children(
                    (can_create && s.widgets_online() && w.error.is_none()).then(|| {
                        primary_btn("widget-new", "New widget", k, t, |st| {
                            st.widget_page(Page::Create)
                        })
                    }),
                )
                .child(secondary_btn(
                    "widget-refresh",
                    "Refresh",
                    k,
                    t,
                    DesktopState::open_widgets,
                )),
        )
        .child(
            TextInput::new(&w.query)
                .label("Search widgets")
                .placeholder("Search widgets by name, owner or ID…")
                .width(None)
                .autofocus()
                .on_edit(|st: &mut DesktopState| &mut st.widgets.query)
                .build(k)
                .key("widget-query"),
        );
    let q = w.query.text.trim().to_lowercase();
    let mut count = 0;
    for (item, favorite) in s.widget_index.ranked(&w.items, |it| &it.id) {
        if ![
            &item.name,
            &item.owner_name,
            &item.id,
            item.description.as_deref().unwrap_or_default(),
        ]
        .iter()
        .any(|v| v.to_lowercase().contains(&q))
        {
            continue;
        }
        count += 1;
        let id = item.id.clone();
        let summary = format!(
            "{} · {} · {} · v{}",
            item.owner_name,
            item.scope,
            item.effective_role.as_deref().unwrap_or("viewer"),
            item.newest_version
        );
        let open = sheet_button(
                row()
                    .key(format!("widget-row-{id}"))
                    .min_w(0.)
                    .grow(1.)
                    .shrink()
                    .gap(12.)
                    .items_center()
                    .padding(14.)
                    .radius(t.r_card)
                    .fill(t.card)
                    .hover_fill(k.c.hover)
                    .border(1., t.hair_strong)
                    .child(icons::svg(&icons::GRID, 18., t.brand).a11y_hidden())
                    .child(
                        col()
                            .min_w(0.)
                            .grow(1.)
                            .gap(4.)
                            .child(
                                text(&item.name)
                                    .font(k.ty.ui_medium)
                                    .color(t.text)
                                    .truncate(),
                            )
                            .child(text(&summary).font(k.ty.small).color(t.muted).truncate()),
                    )
                    .child(icons::svg(&icons::CHEVRON_RIGHT, 14., t.muted).a11y_hidden()),
                &item.name,
                !s.widgets_online(),
                k,
                move |st| st.open_widget(id.clone(), None),
            )
            .description(summary);
        let id = item.id.clone();
        let name = item.name.clone();
        let label = if favorite { format!("Remove {name} from favorites") } else { format!("Favorite {name}") };
        let star = sheet_button(
            row()
                .key(format!("widget-favorite-{id}"))
                .size(36., 36.)
                .center()
                .radius(t.r_control)
                .fill(if favorite { t.brand_soft } else { t.card })
                .hover_fill(k.c.hover)
                .help(label.clone())
                .child(icons::svg(&icons::STAR, 18., if favorite { t.brand } else { t.muted }).a11y_hidden()),
            label,
            false,
            k,
            move |st| st.toggle_widget_favorite(&id, &name),
        );
        body = body.child(row().w_full().gap(8.).items_center().child(open).child(star));
    }
    if count == 0 && w.error.is_none() && s.widgets_online() {
        body = body.child(note(
            if q.is_empty() {
                "No saved widgets yet."
            } else {
                "No widgets match your search."
            },
            k,
            t,
        ));
    }
    body
}

fn action_tx(
    key: &str,
    label: &str,
    k: &Kit,
    t: &PocketTokens,
    press: impl Fn(&mut DesktopState, &mut Tx) + 'static,
) -> El {
    sheet_button_tx(
        row()
            .key(key.to_owned())
            .min_h(36.)
            .items_center()
            .px(12.)
            .radius(t.r_control)
            .fill(t.card)
            .border(1., t.hair_strong)
            .hover_fill(k.c.hover)
            .child(text(label).font(k.ty.ui_medium).color(t.text)),
        label,
        false,
        k,
        press,
    )
}

fn excerpt(value: &str, k: &Kit, t: &PocketTokens) -> El {
    let mut preview: String = value.chars().take(2500).collect();
    if preview.len() < value.len() {
        preview.push('…');
    }
    col()
        .w_full()
        .padding(12.)
        .radius(t.r_row)
        .fill(t.well)
        .child(text(preview).font(k.ty.mono).color(t.body).wrap_anywhere())
}

fn detail(s: &DesktopState, k: &Kit, t: &PocketTokens) -> El {
    let w = &s.widgets;
    let back = secondary_btn(
        "widget-all",
        "All widgets",
        k,
        t,
        DesktopState::open_widgets,
    );
    let Some(d) = &w.detail else { return back };
    let item = &d.thing;
    let id = item.id.clone();
    let version = w.version;
    let cap = &d.access.capabilities;
    let mut body = col()
        .w_full()
        .gap(12.)
        .child(
            actions()
                .child(if w.page == Page::View {
                    back
                } else {
                    secondary_btn(
                        "widget-back",
                        "Back to widget",
                        k,
                        t,
                        DesktopState::cancel_widget,
                    )
                })
                .child(text(&item.name).font(k.ty.body_medium).color(t.text).flow()),
        )
        .child(note(
            &format!(
                "{} · {} · {} · v{version} of {}{}",
                item.owner_name,
                item.scope,
                d.access.role,
                item.newest_version,
                if w.pinned.is_none() {
                    " · Following latest"
                } else {
                    " · Pinned"
                }
            ),
            k,
            t,
        ));
    if !s.widgets_online() {
        return body;
    }
    match w.page {
        Page::Share if cap.admin => return body.child(sharing(s,d,k,t)),
        Page::Delete if cap.admin => return body
            .child(note("Delete this widget, all versions, shared state and links? Sent messages stay in the transcript. This cannot be undone.", k,t))
            .child(actions().child(secondary_btn("widget-keep", "Cancel",k,t,DesktopState::cancel_widget))
                .child(danger_icon_btn("widget-delete-confirm",&icons::TRASH,14.,"Delete permanently",k,t,move |st| st.request_widget(Request::Delete{id:id.clone()})))),
        Page::History => {
            for v in d.versions.iter().rev() {
                let id = id.clone();
                let number = v.version;
                let author = s.app.users.iter().find(|u| u.id == v.by).map(|p|p.name.as_str()).unwrap_or(&v.by);
                body = body.child(actions().child(compact_btn(format!("widget-version-{number}"),&format!("Version {number}"),k,t,move |st| st.open_widget(id.clone(),Some(number))))
                    .child(note(&format!("{} · {}{}",author,pp_state::format_bytes(v.size as f64), if number == version {" · Selected"} else {""}),k,t)));
            }
            return body;
        }
        Page::Send => {
            let session = w.session.unwrap_or_default();
            let title = s.app.sessions.iter().find(|it|it.id == session).and_then(|it|it.title.as_deref()).unwrap_or("Session");
            return body.child(note(&format!("Send JSON to {title} (#{session}) as {}. Everyone in the session can read it. Pi will receive it as a message.",s.app.user.name),k,t))
                .child(TextArea::new(&w.message).label("Message JSON").placeholder("{\"answer\":42}").rows(4).width(None).autofocus().return_inserts_newline(true)
                    .on_edit(|st:&mut DesktopState| &mut st.widgets.message).build(k).key("widget-message"))
                .child(actions().child(primary_btn("widget-send-confirm","Send to session",k,t,DesktopState::send_widget)));
        }
        _ => {}
    }
    let mut tools = actions();
    if crate::webview::AVAILABLE || widgets_run_from(&s.app.server_url) {
        let id = id.clone();
        tools = tools.child(compact_btn("widget-run", if crate::webview::AVAILABLE { "Run" } else { "Run in browser" }, k, t, move |st| {
            st.run_widget(&id);
        }));
    }
    if crate::webview::AVAILABLE && widgets_run_from(&s.app.server_url) {
        let id = id.clone();
        tools = tools.child(compact_btn("widget-browser", "Run in browser", k, t, move |st| {
            st.run_widget_in_browser(&id);
        }));
    }
    let label = if s.widget_index.favorite(&id) { "Remove favorite" } else { "Favorite" };
    let favorite_id = id.clone();
    let name = item.name.clone();
    tools = tools.child(compact_btn("widget-favorite", label, k, t, move |st| {
        st.toggle_widget_favorite(&favorite_id, &name);
    }));
    if let Some(url) = signed_widget_url(&s.app.server_url, &id, w.pinned) {
        tools = tools.child(action_tx("widget-copy-signed", "Copy signed-in link", k, t, move |st, tx| {
            tx.copy(url.clone());
            st.app.push_notice("info", "Link copied. Only people with access can open it.");
        }));
    }
    tools = tools.child(compact_btn("widget-history", "Versions", k, t, |st| {
        st.widget_page(Page::History)
    }));
    if w.pinned.is_some() {
        let id = id.clone();
        tools = tools.child(compact_btn("widget-latest", "Latest", k, t, move |st| {
            st.open_widget(id.clone(), None)
        }));
    }
    if cap.write && version == item.newest_version {
        tools = tools.child(compact_btn("widget-edit", "Edit HTML", k, t, |st| {
            st.widget_page(Page::Edit)
        }));
    }
    if cap.admin {
        tools = tools
            .child(compact_btn("widget-share", "Share & access", k, t, |st| {
                st.widget_page(Page::Share)
            }))
            .child(danger_icon_btn(
                "widget-delete",
                &icons::TRASH,
                14.,
                "Delete",
                k,
                t,
                |st| st.widget_page(Page::Delete),
            ));
    }
    if s.app.active_session.is_some() && !matches!(s.app.user.role.as_str(), "" | "viewer") {
        tools = tools.child(compact_btn("widget-send", "Send JSON…", k, t, |st| {
            st.widget_page(Page::Send)
        }));
    }
    body = body.child(tools).child(note(
        if crate::webview::AVAILABLE {
            "A widget cannot read your sign-in. Ordinary pages can contact HTTPS sites. Pages that ask for live data need a compatible server and your permission."
        } else {
            "Widgets run in your browser. Ordinary pages can contact HTTPS sites. Live data needs a compatible server and your permission."
        },
        k,
        t,
    ));
    if let Some(state) = &w.state {
        let names = w
            .people
            .iter()
            .map(|p| p.name.as_str())
            .collect::<Vec<_>>()
            .join(", ");
        let status = if names.is_empty() {
            "No live viewers".into()
        } else {
            format!("Live viewers: {names}")
        };
        body = body
            .child(
                actions()
                    .child(note(
                        &format!("Shared state r{} · {status}", state.revision),
                        k,
                        t,
                    ))
                    .child(action_tx(
                        "widget-copy-state",
                        "Copy JSON",
                        k,
                        t,
                        |st, tx| {
                            if let Some(state) = &st.widgets.state {
                                tx.copy(state.value.to_string());
                            }
                        },
                    )),
            )
            .child(excerpt(&state.value.to_string(), k, t));
    } else {
        body = body.child(note("Loading shared state and presence…", k, t));
    }
    body.child(actions().child(note("HTML source", k, t)).child(action_tx(
        "widget-copy",
        "Copy HTML",
        k,
        t,
        |st, tx| tx.copy(st.widgets.html.text.clone()),
    )))
    .child(excerpt(&w.html.text, k, t))
}

fn sharing(
    s: &DesktopState,
    d: &pp_protocol::client::widgets::Detail,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let w = &s.widgets;
    if !w.access_ready {
        return secondary_btn("widget-access-retry", "Retry loading access", k, t, |st| {
            st.widget_page(Page::Share)
        });
    }
    let item = &d.thing;
    let version = w.version;
    let id = item.id.clone();
    let mut visibility = actions();
    for (scope, label, session) in [
        ("private", "Private", None),
        ("shared", "All signed-in users", None),
        ("session", "This session", s.app.active_session),
    ] {
        if scope == "session" && session.is_none() {
            continue;
        }
        let key = format!("widget-scope-{scope}");
        let current = w.scope == scope && w.scope_session == session;
        let label = if current {
            format!("✓ {label}")
        } else {
            label.into()
        };
        visibility = visibility.child(compact_btn(key, &label, k, t, move |st| {
            st.widgets.scope = scope.into();
            st.widgets.scope_session = session;
        }));
    }
    if s.app.sessions.iter().any(|item| !item.is_archived()) {
        visibility = visibility.child(compact_btn("widget-scope-pick", "Choose session…", k, t, |st| {
            st.widgets.choosing_scope = !st.widgets.choosing_scope;
        }));
    }
    let permissions = "Viewers can read HTML and change shared state. Private keeps individual grants and public links.";
    let mut body = col()
        .w_full()
        .gap(12.)
        .child(
            TextInput::new(&w.title)
                .label("Widget name")
                .width(None)
                .on_edit(|st: &mut DesktopState| &mut st.widgets.title)
                .build(k)
                .key("widget-rename"),
        )
        .child(
            TextInput::new(&w.description)
                .label("Widget description")
                .placeholder("Description")
                .width(None)
                .on_edit(|st: &mut DesktopState| &mut st.widgets.description)
                .build(k)
                .key("widget-description"),
        )
        .child(note(permissions, k, t))
        .child(visibility);
    if w.choosing_scope {
        let mut list = col().w_full().gap(4.).max_h(150.).scroll(ScrollSpec::default());
        for session in s.app.sessions.iter().filter(|item| !item.is_archived()) {
            let target = session.id;
            let label = format!("{} (#{target})", session.display_title());
            list = list.child(compact_btn(format!("widget-scope-{target}"), &label, k, t, move |st| {
                st.widgets.scope = "session".into();
                st.widgets.scope_session = Some(target);
                st.widgets.choosing_scope = false;
            }));
        }
        body = body.child(list);
    }
    if let Some(session) = w.scope_session {
        body =
            body.child(note(&format!("Session #{session}"), k, t).key("widget-scope-session-id"));
    }
    let revision = item.revision;
    if w.share_revision != Some(revision) {
        body = body
            .child(
                note(
                    "Settings changed. Copy your edits before loading the current settings.",
                    k,
                    t,
                )
                .key("widget-share-conflict"),
            )
            .child(actions().child(secondary_btn(
                "widget-discard",
                "Discard edits and reload",
                k,
                t,
                |st| st.widgets.reset_share_edits(),
            )));
    } else {
        body = body.child(actions().child(primary_btn(
            "widget-apply",
            "Save settings",
            k,
            t,
            move |st| {
                let w = &st.widgets;
                if w.description.text.encode_utf16().count() > 500 {
                    st.widgets.error = Some("Enter a description of at most 500 characters.".into());
                    return;
                }
                st.request_widget(Request::Update {
                    id: id.clone(),
                    name: w.title.text.trim().into(),
                    description: w.description.text.clone(),
                    scope: w.scope.clone(),
                    session: w.scope_session,
                    revision,
                });
            },
        )));
    }
    let id = item.id.clone();
    let mut versions = actions();
    for (follow, label) in [(false, format!("Only v{version}")), (true, "Follow latest, including future scripts".into())] {
        let label = if follow == w.follow_latest { format!("✓ {label}") } else { label };
        versions = versions.child(compact_btn(format!("widget-public-follow-{follow}"), &label, k, t, move |st| {
            st.widgets.follow_latest = follow;
        }));
    }
    let mut expiry = actions();
    for (value, label) in [(Expiry::Day, "1 day"), (Expiry::Week, "7 days"), (Expiry::Month, "30 days"), (Expiry::Never, "Until revoked")] {
        let label = if value == w.expiry { format!("✓ {label}") } else { label.into() };
        expiry = expiry.child(compact_btn(format!("widget-expiry-{value:?}"), &label, k, t, move |st| st.widgets.expiry = value));
    }
    let pin = (!w.follow_latest).then_some(version);
    let hours = w.expiry.hours();
    body = body
        .child(note(
            "Anyone with a public link can see and run the HTML without signing in. No widget bridge, shared state, messages or live data.",
            k,
            t,
        ))
        .child(versions)
        .child(expiry)
        .child(actions().child(secondary_btn(
            "widget-link",
            "Create public link",
            k,
            t,
            move |st| {
                st.request_widget(Request::Share { id: id.clone(), version: pin, hours })
            },
        )));
    let utc = TzData::from_fixed_offset(0);
    for (idx, share) in w.shares.iter().enumerate() {
        let id = item.id.clone();
        let token = share.token.clone();
        let label = format!(
            "Link {} · {} · {}",
            idx + 1,
            share.version.map_or("Latest".into(), |v| format!("v{v}")),
            share.expires_at.map_or_else(
                || "Until revoked".into(),
                |ms| {
                    let dt = local_datetime(ms, &utc);
                    format!("Expires {} {} UTC", format_date_ymd(dt), format_time_hm(dt))
                }
            )
        );
        let mut line = actions()
            .key(format!("widget-link-row-{idx}"))
            .child(note(&label, k, t));
        if let Some(url) = share_url(&s.app.server_url, &token) {
            line = line.child(
                action_tx(
                    &format!("widget-copy-link-{idx}"),
                    "Copy link",
                    k,
                    t,
                    move |st, tx| {
                        tx.copy(url.clone());
                        st.app.push_notice("info", "Widget link copied.");
                    },
                )
                .label(format!("Copy link {}", idx + 1)),
            );
        }
        body = body.child(
            line.child(
                compact_btn(format!("widget-revoke-{idx}"), "Revoke", k, t, move |st| {
                    st.request_widget(Request::Revoke {
                        id: id.clone(),
                        token: token.clone(),
                    })
                })
                .label(format!("Revoke link {}", idx + 1)),
            ),
        );
    }
    body = body.child(note("Individual grants · participants and editors can publish HTML. Admins can share or delete. Choose a role to apply it now.",k,t));
    let mut people = std::collections::BTreeMap::new();
    for p in &s.app.users {
        if p.id != item.owner_id && p.role != "owner" {
            people.insert(&p.id, (&p.name, "none"));
        }
    }
    for g in &w.grants {
        if !g.owner {
            people.insert(&g.person_id, (&g.name, g.role.as_str()));
        }
    }
    for (person, (name, current)) in people {
        let mut line = actions().key(format!("widget-person-{person}")).child(note(
            &format!("{name} · {current}"),
            k,
            t,
        ));
        for role in ["viewer", "participant", "editor", "admin", "none"] {
            if role == current {
                continue;
            }
            let id = item.id.clone();
            let label = if role == "none" {
                format!("Remove grant for {name} ({person})")
            } else {
                format!("Set {role} access for {name} ({person})")
            };
            let person = person.clone();
            line = line.child(
                compact_btn(
                    format!("widget-grant-{person}-{role}"),
                    if role == "none" { "Remove" } else { role },
                    k,
                    t,
                    move |st| {
                        st.request_widget(Request::Grant {
                            id: id.clone(),
                            person: person.clone(),
                            role: role.into(),
                        })
                    },
                )
                .label(label),
            );
        }
        body = body.child(line);
    }
    body
}
