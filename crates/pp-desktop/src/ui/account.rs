use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::path::PathBuf;

use pp_protocol::types::{GuardDisplayState, GuardStatus};
use pp_state::{ActiveModal, AppAction, ConnectionStatus, RailDestination};
use rune::{
    Color, Cursor, El, FileDialogOptions, Icon, ScrollSpec, SurfaceFit, TextEdit, TextStyle, Tx,
    col, el, row, text,
};
use rune_kit::{Kit, TextInput, headless};

use crate::app_state::DesktopState;
use crate::text_flow::TextFlow;
use crate::theme_kit::{PocketScrollBar, PocketTokens, color_u32};
use crate::ui::icons;
use crate::ui::sheets_settings::widgets::{kit_focus_ring, sheet_button};
use crate::ui::sidebar::{render_sidebar_section_label, sidebar_action_row};
use crate::worker::BackendCommand;
use crate::worker::cmd_account::normalize_account_name;

/// Boxed UI state for the Account sidebar page (kept off `DesktopState`'s inline stack frame).
#[derive(Default)]
pub struct AccountUiState {
    /// Account card "Your name" text field (P-041).
    pub name_edit: TextEdit,
    /// Last `app.user.name` synced into `name_edit` so server updates do not clobber local typing (P-041).
    pub name_synced: String,
    /// True while `POST /api/me { name }` is in flight (P-041).
    pub name_saving: bool,
    /// Previous name before an optimistic save, restored if the server rejects it (P-041).
    pub name_prev: Option<String>,
    /// True while uploading or removing the user's profile photo (P-048).
    pub avatar_busy: bool,
    /// Previous avatar version before an optimistic removal, restored if the server rejects it (P-048).
    pub avatar_prev: Option<u64>,
}

static LOGOUT_ICON: Icon = Icon {
    name: "logout",
    view: 24.0,
    body: r#"<path d="M9 21H5a2 2 0 01-2-2V5a2 2 0 012-2h4M16 17l5-5-5-5M21 12H9" fill="none" stroke="currentColor" stroke-width="1.85" stroke-linecap="round" stroke-linejoin="round"/>"#,
};

static UPLOAD_ICON: Icon = Icon {
    name: "upload",
    view: 24.0,
    body: r#"<path d="M21 15v4a2 2 0 01-2 2H5a2 2 0 01-2-2v-4M17 8l-5-5-5 5M12 3v12" fill="none" stroke="currentColor" stroke-width="1.85" stroke-linecap="round" stroke-linejoin="round"/>"#,
};

/// Deterministic hash matching `web/avatar.js` `hashOf`.
fn hash_of(text: &str) -> u32 {
    let mut hash: u32 = 0;
    for unit in text.encode_utf16() {
        hash = hash.wrapping_mul(31).wrapping_add(u32::from(unit));
    }
    hash
}

/// Deterministic theme color per person matching `web/avatar.js` `personColor`.
pub(crate) fn person_color(id: &str, s: &DesktopState) -> Color {
    let spec = s.palette_spec();
    let colors = [
        color_u32(spec.blue),
        color_u32(spec.green),
        color_u32(spec.yellow),
        color_u32(spec.magenta),
        color_u32(spec.cyan),
        color_u32(spec.red),
        color_u32(spec.brand),
        color_u32(spec.fg_bright),
    ];
    colors[(hash_of(id) as usize) % colors.len()]
}

/// Avatar initials matching `web/avatar.js` `initials` (`"Jordan - Mac"` -> `"JM"`, `"alex"` -> `"AL"`).
pub(crate) fn avatar_initials(name: &str) -> String {
    let words: Vec<&str> = name
        .trim()
        .split(|c: char| c.is_whitespace() || matches!(c, '-' | '_' | '.'))
        .filter(|w| !w.is_empty())
        .collect();
    let Some(first) = words.first() else {
        return "?".to_string();
    };
    let mut chars = first.chars();
    let c1 = chars.next().unwrap_or('?');
    let c2 = if words.len() > 1 {
        words[1].chars().next()
    } else {
        chars.next()
    };
    let mut out = String::new();
    for ch in c1.to_uppercase() {
        out.push(ch);
    }
    if let Some(second) = c2 {
        for ch in second.to_uppercase() {
            out.push(ch);
        }
    }
    out
}

impl DesktopState {
    /// Image-cache key for a person's avatar at a specific version (`GET /api/avatar/:id?v=<version>`).
    pub fn avatar_image_key(user_id: &str, version: u64) -> String {
        format!("avatar:{user_id}:{version}")
    }

    /// Resolves a person's avatar version from `direct` or `self.app.users` (matching `web/avatar.js`).
    pub fn avatar_version_for(&self, user_id: &str, direct: Option<u64>) -> Option<u64> {
        direct.or_else(|| {
            if user_id.is_empty() {
                return None;
            }
            self.app
                .users
                .iter()
                .find(|u| u.id == user_id)
                .and_then(|u| u.avatar)
        })
    }

    /// View-safe deduplicated avatar fetch through the off-thread image cache (P-048).
    pub fn request_avatar_image(&self, user_id: &str, version: u64) {
        if self.app.demo_mode || user_id.is_empty() {
            return;
        }
        let Some(tx) = &self.cmd_tx else {
            return;
        };
        let key = Self::avatar_image_key(user_id, version);
        if self.decoded_images.contains_key(&key)
            || self.image_requests_inflight.contains(&key)
            || self.image_fetch_failed.contains(&key)
        {
            return;
        }
        let inserted = self
            .image_auto_requested
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(key);
        if !inserted {
            return;
        }
        let _ = tx.send(BackendCommand::FetchAvatar {
            user_id: user_id.to_string(),
            version,
        });
    }

    /// Syncs `account_ui.name_edit` with `self.app.user.name` when the user has no unsaved local edit.
    pub fn sync_account_name_from_state(&mut self) {
        let server_name = self.app.user.name.clone();
        let untouched = self.account_ui.name_edit.text == self.account_ui.name_synced
            || self.account_ui.name_edit.text.trim().is_empty();
        self.account_ui.name_synced = server_name.clone();
        if untouched && !server_name.is_empty() {
            self.account_ui.name_edit.replace_text(&server_name);
        }
    }

    /// Saves the display name in `account_ui.name_edit` via `POST /api/me { name }` (P-041).
    pub fn save_account_name(&mut self) {
        let name = normalize_account_name(&self.account_ui.name_edit.text);
        if name.is_empty() {
            self.app.push_notice("warning", "Enter a name.");
            return;
        }
        let prev = self.app.user.name.clone();
        self.app.user.name = name.clone();
        if !self.app.user.id.is_empty()
            && let Some(person) = self
                .app
                .users
                .iter_mut()
                .find(|u| u.id == self.app.user.id)
        {
            person.name = name.clone();
        }
        self.account_ui.name_edit.replace_text(&name);
        self.account_ui.name_synced = name.clone();

        if self.app.demo_mode || self.cmd_tx.is_none() {
            self.app.push_notice("info", "Name saved.");
            return;
        }

        self.account_ui.name_prev = Some(prev);
        self.account_ui.name_saving = true;
        self.send_command(BackendCommand::SetMyName { name });
    }

    pub(crate) fn on_my_name_saved(&mut self, name: String) {
        self.account_ui.name_saving = false;
        self.account_ui.name_prev = None;
        self.app.user.name = name.clone();
        if !self.app.user.id.is_empty()
            && let Some(person) = self
                .app
                .users
                .iter_mut()
                .find(|u| u.id == self.app.user.id)
        {
            person.name = name.clone();
        }
        if self.account_ui.name_edit.text == self.account_ui.name_synced {
            self.account_ui.name_edit.replace_text(&name);
        }
        self.account_ui.name_synced = name;
        self.app.push_notice("info", "Name saved.");
    }

    pub(crate) fn on_my_name_save_failed(&mut self) {
        self.account_ui.name_saving = false;
        if let Some(prev) = self.account_ui.name_prev.take() {
            self.app.user.name = prev.clone();
            if !self.app.user.id.is_empty()
                && let Some(person) = self
                    .app
                    .users
                    .iter_mut()
                    .find(|u| u.id == self.app.user.id)
            {
                person.name = prev.clone();
            }
            if self.account_ui.name_edit.text == self.account_ui.name_synced {
                self.account_ui.name_edit.replace_text(&prev);
            }
            self.account_ui.name_synced = prev;
        }
    }

    /// Queues an off-thread profile photo upload from `path` (`POST /api/me/avatar`, P-048).
    pub fn upload_avatar_from_path(&mut self, path: PathBuf) {
        if self.app.demo_mode || self.cmd_tx.is_none() {
            self.app
                .push_notice("info", "Connect to a server to change your profile photo.");
            return;
        }
        self.account_ui.avatar_busy = true;
        self.account_ui.avatar_prev = None;
        self.send_command(BackendCommand::UploadAvatar { path });
    }

    /// Removes the current user's profile photo (`DELETE /api/me/avatar`, P-048).
    pub fn remove_avatar(&mut self) {
        let prev = if !self.app.user.id.is_empty() {
            self.app
                .users
                .iter_mut()
                .find(|u| u.id == self.app.user.id)
                .and_then(|u| u.avatar.take())
        } else {
            None
        };
        if self.app.demo_mode || self.cmd_tx.is_none() {
            self.app.push_notice("info", "Profile photo removed.");
            return;
        }
        self.account_ui.avatar_prev = prev;
        self.account_ui.avatar_busy = true;
        self.send_command(BackendCommand::RemoveAvatar);
    }

    pub(crate) fn on_avatar_updated(&mut self) {
        self.account_ui.avatar_busy = false;
        self.account_ui.avatar_prev = None;
        self.app.push_notice("info", "Profile photo updated.");
    }

    pub(crate) fn on_avatar_removed(&mut self) {
        self.account_ui.avatar_busy = false;
        self.account_ui.avatar_prev = None;
        if !self.app.user.id.is_empty()
            && let Some(person) = self
                .app
                .users
                .iter_mut()
                .find(|u| u.id == self.app.user.id)
        {
            person.avatar = None;
        }
        self.app.push_notice("info", "Profile photo removed.");
    }

    pub(crate) fn on_avatar_action_failed(&mut self) {
        self.account_ui.avatar_busy = false;
        if let Some(prev) = self.account_ui.avatar_prev.take()
            && !self.app.user.id.is_empty()
            && let Some(person) = self
                .app
                .users
                .iter_mut()
                .find(|u| u.id == self.app.user.id)
        {
            person.avatar = Some(prev);
        }
    }

    /// Signs out of the current server (`POST /api/logout`), forgets only this server's key in
    /// memory (never touching other servers, and never writing or logging a key), and opens the
    /// Connect dialog for this server (P-042).
    pub fn sign_out(&mut self) {
        if !self.app.demo_mode && self.cmd_tx.is_some() {
            self.send_command(BackendCommand::SignOut);
        }
        self.complete_sign_out();
    }

    pub(crate) fn on_signed_out_event(&mut self) {
        if self.app.connection != ConnectionStatus::Disconnected
            || self.app.active_modal != Some(ActiveModal::Connect)
            || !self.app.server_token.is_empty()
        {
            self.complete_sign_out();
        }
    }

    /// Applies the local sign-out state transition for the current server.
    pub fn complete_sign_out(&mut self) {
        let server_url = self.app.server_url.clone();
        let origin = pp_state::normalize_origin(&server_url);

        self.app.server_token.clear();
        self.app.pending_connect_token = None;
        self.app.pending_token_found = false;
        self.saved_server_url = None;
        self.fallback_saved_url = None;
        self.fallback_saved_kept = false;
        if let Some(orig) = origin.as_deref() {
            self.app.server_tokens.remove(orig);
            self.app.found_token_origins.remove(orig);
        }

        self.forget_server_scope();
        self.app.user = Default::default();
        self.account_ui.name_edit.clear();
        self.account_ui.name_synced.clear();
        self.account_ui.name_saving = false;
        self.account_ui.name_prev = None;
        self.account_ui.avatar_busy = false;
        self.account_ui.avatar_prev = None;

        self.app.connection = ConnectionStatus::Disconnected;
        self.app.connect_trial = None;
        self.app.connect_error = None;
        self.app.connect_keeps_current = false;

        self.connect_url_edit.replace_text(&server_url);
        self.connect_token_edit.clear();
        self.connect_url_origin = origin;
        self.connect_token_origin = None;
        self.connect_token_hint = false;
        self.app.active_modal = Some(ActiveModal::Connect);
    }

    /// Restarts the connected server when the current user is the owner and `server.supervised` is
    /// true (P-043).
    pub fn restart_server(&mut self) {
        if !can_restart_server(self) {
            return;
        }
        if self.app.demo_mode || self.cmd_tx.is_none() {
            self.app.push_notice(
                "info",
                "Restarting… Running work continues after the restart.",
            );
            return;
        }
        self.dispatch(AppAction::RestartServer);
    }
}

/// Whether the Restart Server action is permitted and shown (owner only, supervised server, P-043).
pub(crate) fn can_restart_server(s: &DesktopState) -> bool {
    s.app.user.role.eq_ignore_ascii_case("owner") && s.app.server_meta.supervised
}

/// Memo key for the rail account button's avatar state.
pub(crate) fn rail_avatar_memo_key(s: &DesktopState) -> (Option<u64>, bool) {
    let ver = s.avatar_version_for(&s.app.user.id, None);
    let loaded = ver.is_some_and(|v| {
        s.decoded_images
            .get(&DesktopState::avatar_image_key(&s.app.user.id, v))
            .is_some_and(|img| img.error().is_none())
    });
    (ver, loaded)
}

/// Memo key for `sidebar-panel` when `RailDestination::Account` is open.
pub(crate) fn account_memo_key(s: &DesktopState) -> u64 {
    if s.app.rail_dest != RailDestination::Account {
        return 0;
    }
    let mut h = DefaultHasher::new();
    s.app.user.id.hash(&mut h);
    s.app.user.name.hash(&mut h);
    s.app.user.role.hash(&mut h);
    s.app.server_url.hash(&mut h);
    s.app.server_meta.supervised.hash(&mut h);
    s.app.users.len().hash(&mut h);
    s.app.models.len().hash(&mut h);
    s.app.usage_summary.hash(&mut h);
    s.account_ui.name_edit.text.hash(&mut h);
    s.account_ui.name_saving.hash(&mut h);
    s.account_ui.avatar_busy.hash(&mut h);
    rail_avatar_memo_key(s).hash(&mut h);
    h.finish()
}

/// Renders a circular person avatar: their `/api/avatar/:id` picture from the image cache when
/// available, falling back to theme-colored initials matching `web/avatar.js` (P-048).
#[allow(clippy::too_many_arguments)]
pub(crate) fn render_avatar_circle(
    s: &DesktopState,
    key: String,
    user_id: &str,
    name: &str,
    direct_avatar: Option<u64>,
    size: f32,
    border_color: Color,
    t: &PocketTokens,
) -> El {
    let radius = size * 0.5;
    if let Some(ver) = s.avatar_version_for(user_id, direct_avatar) {
        s.request_avatar_image(user_id, ver);
        let cache_key = DesktopState::avatar_image_key(user_id, ver);
        if let Some(img) = s.decoded_images.get(&cache_key)
            && img.error().is_none()
        {
            return el()
                .key(key)
                .size(size, size)
                .radius(radius)
                .clip_rounded(radius)
                .fill(t.well)
                .border(1.0, border_color)
                .pixels_fit(img.pixels(), SurfaceFit::Fill);
        }
    }

    let letters = avatar_initials(name);
    let bg = if user_id.is_empty() {
        t.brand_soft
    } else {
        person_color(user_id, s)
    };
    let fg = if user_id.is_empty() {
        t.brand
    } else {
        t.ink_on(bg)
    };
    let font_size = (size * if letters.chars().count() > 1 { 0.4 } else { 0.5 }).max(8.0);
    el().key(key)
        .size(size, size)
        .radius(radius)
        .fill(bg)
        .border(1.0, border_color)
        .center()
        .child(
            text(letters)
                .font(TextStyle::new(font_size, 650.0).lh((font_size + 2.0).round()))
                .color(fg)
                .a11y_hidden(),
        )
}

fn sheet_button_tx(
    content: El,
    label: impl Into<String>,
    disabled: bool,
    k: &Kit,
    on_press: impl Fn(&mut DesktopState, &mut Tx) + 'static,
) -> El {
    if disabled {
        headless::Button::new(k.disabled_dim(content, true))
            .label(label)
            .disabled(true)
            .build()
    } else {
        let content = kit_focus_ring(content.cursor(Cursor::Pointer).hit(), k);
        headless::Button::new(content)
            .label(label)
            .press_on_return(true)
            .on_press(on_press)
            .build()
    }
}

fn account_guard_status(guard: &GuardStatus, t: &PocketTokens) -> (String, Color) {
    match guard.display_state() {
        GuardDisplayState::Active => {
            let label = match guard
                .mode
                .as_deref()
                .map(str::trim)
                .filter(|m| !m.is_empty() && !m.eq_ignore_ascii_case("active"))
            {
                Some(mode) => format!("Active · {mode}"),
                None => "Active".to_string(),
            };
            (label, t.ok)
        }
        GuardDisplayState::Failed => ("Failed to load".to_string(), t.err),
        GuardDisplayState::Off if guard.available || guard.ready => ("Off".to_string(), t.warn),
        GuardDisplayState::Off => ("Not installed".to_string(), t.muted),
    }
}

pub(super) fn render_account_page(s: &DesktopState, t: &PocketTokens, k: &Kit) -> El {
    let header = row()
        .key("sidebar-account-header")
        .w_full()
        .px(12.0)
        .pt(12.0)
        .pb(10.0)
        .items_center()
        .child(
            text("Account")
                .font(TextStyle::new(15.5, 650.0).lh(20.0).tracking(-0.15))
                .color(t.text),
        );

    let user_name = if s.app.user.name.trim().is_empty() {
        "Local Operator"
    } else {
        s.app.user.name.as_str()
    };
    let user_role = if s.app.user.role.trim().is_empty() {
        "member"
    } else {
        s.app.user.role.as_str()
    };
    let has_avatar = s.avatar_version_for(&s.app.user.id, None).is_some();

    let (conn_color, conn_bg) = match &s.app.connection {
        ConnectionStatus::Connected { .. } => (t.ok, t.ok_soft),
        ConnectionStatus::Discovering
        | ConnectionStatus::Connecting { .. }
        | ConnectionStatus::Reconnecting { .. } => (t.warn, t.warn_soft),
        ConnectionStatus::Disconnected | ConnectionStatus::Error { .. } => (t.err, t.err_soft),
    };

    let server_url = if s.app.server_url.is_empty() {
        "Not connected"
    } else {
        s.app.server_url.as_str()
    };

    let (guard_status, guard_color) = account_guard_status(&s.app.guard, t);

    let avatar_el = render_avatar_circle(
        s,
        "account-profile-avatar".to_string(),
        &s.app.user.id,
        user_name,
        None,
        44.0,
        t.hair_strong,
        t,
    );

    let upload_label = if has_avatar {
        "Change photo"
    } else {
        "Add photo"
    };
    let upload_btn = sheet_button_tx(
        row()
            .key("account-avatar-upload")
            .min_h(26.0)
            .px(9.0)
            .py(4.5)
            .gap(5.0)
            .items_center()
            .radius(t.r_control)
            .fill(t.card)
            .border(1.0, t.hair_strong)
            .hover_fill(k.c.hover)
            .child(icons::svg(&UPLOAD_ICON, 12.5, t.muted).a11y_hidden())
            .child(text(upload_label).font(k.ty.small_medium).color(t.text)),
        upload_label,
        s.account_ui.avatar_busy,
        k,
        |st: &mut DesktopState, tx: &mut Tx| {
            // SI-02: with no file chooser, say so and ask for no dialog.
            if crate::file_dialogs::chooser_available() == Some(false) {
                st.app
                    .push_notice("error", crate::file_dialogs::NO_CHOOSER_NOTICE);
                return;
            }
            tx.open_file(
                FileDialogOptions {
                    title: "Choose profile photo".into(),
                    filters: vec![(
                        "Images (PNG, JPEG)".into(),
                        vec!["png".into(), "jpg".into(), "jpeg".into()],
                    )],
                    ..Default::default()
                },
                |st: &mut DesktopState, res, _| match res {
                    Ok(Some(path)) => {
                        st.upload_avatar_from_path(path);
                    }
                    Ok(None) => {}
                    Err(err) => {
                        let raw = err.to_string();
                        let message = if crate::file_dialogs::is_no_chooser_error(&raw) {
                            crate::file_dialogs::NO_CHOOSER_NOTICE.to_string()
                        } else {
                            crate::file_dialogs::refusal_notice(
                                "Cannot open the file dialog",
                                &raw,
                            )
                        };
                        st.app.push_notice("error", message);
                    }
                },
            );
        },
    );

    let mut photo_actions = row()
        .key("account-avatar-actions")
        .w_full()
        .gap(6.0)
        .flex_wrap()
        .items_center()
        .child(upload_btn);

    if has_avatar {
        let remove_btn = sheet_button(
            row()
                .key("account-avatar-remove")
                .min_h(26.0)
                .px(9.0)
                .py(4.5)
                .gap(5.0)
                .items_center()
                .radius(t.r_control)
                .fill(Color::TRANSPARENT)
                .border(1.0, t.hair)
                .hover_fill(k.c.hover)
                .child(icons::svg(&icons::TRASH, 12.0, t.muted).a11y_hidden())
                .child(text("Remove photo").font(k.ty.small_medium).color(t.muted)),
            "Remove photo",
            s.account_ui.avatar_busy,
            k,
            |st: &mut DesktopState| {
                st.remove_avatar();
            },
        );
        photo_actions = photo_actions.child(remove_btn);
    }

    let save_disabled = s.account_ui.name_saving || s.account_ui.name_edit.text.trim().is_empty();
    let save_label = if s.account_ui.name_saving {
        "Saving…"
    } else {
        "Save"
    };
    let save_btn = sheet_button(
        row()
            .key("account-save-name")
            .min_h(30.0)
            .px(10.0)
            .py(5.5)
            .items_center()
            .radius(t.r_control)
            .fill(t.brand_fill)
            .hover_fill(t.brand_fill_hover)
            .child(
                text(save_label)
                    .font(k.ty.small_medium)
                    .color(t.brand_fill_ink),
            ),
        "Save name",
        save_disabled,
        k,
        |st: &mut DesktopState| {
            st.save_account_name();
        },
    );

    let name_editor = col()
        .key("account-name-field")
        .w_full()
        .min_w(0.0)
        .gap(4.0)
        .child(text("Your name").font(k.ty.small_medium).color(t.muted))
        .child(
            row()
                .w_full()
                .min_w(0.0)
                .gap(6.0)
                .items_center()
                .child(
                    col()
                        .key("account-name-input")
                        .grow(1.0)
                        .shrink()
                        .min_w(0.0)
                        .child(
                            TextInput::new(&s.account_ui.name_edit)
                                .label("Your name")
                                .placeholder(user_name)
                                .width(None)
                                .height(30.0)
                                .disabled(s.account_ui.name_saving)
                                .on_edit(|st: &mut DesktopState| &mut st.account_ui.name_edit)
                                .on_submit(|st: &mut DesktopState, _tx: &mut Tx| {
                                    st.save_account_name();
                                })
                                .build(k),
                        ),
                )
                .child(save_btn),
        );

    let profile_section = col()
        .w_full()
        .min_w(0.0)
        .px(10.0)
        .py(8.0)
        .gap(8.0)
        .child(
            row()
                .w_full()
                .min_w(0.0)
                .gap(10.0)
                .items_center()
                .child(avatar_el)
                .child(
                    col()
                        .grow(1.0)
                        .shrink()
                        .min_w(0.0)
                        .gap(3.0)
                        .child(
                            row()
                                .w_full()
                                .min_w(0.0)
                                .gap(6.0)
                                .items_center()
                                .child(
                                    text(user_name)
                                        .key("account-profile-name")
                                        .font(TextStyle::new(13.5, 600.0).lh(18.0))
                                        .color(t.text)
                                        .grow(1.0)
                                        .shrink()
                                        .min_w(0.0)
                                        .truncate(),
                                )
                                .child(
                                    el().px(6.5)
                                        .py(1.5)
                                        .radius(t.r_pill)
                                        .fill(t.brand_soft)
                                        .fluid()
                                        .child(
                                            text(user_role)
                                                .font(k.ty.small_medium)
                                                .color(t.brand)
                                                .truncate(),
                                        ),
                                ),
                        )
                        .child(
                            text(format!(
                                "{} team members · {} models",
                                s.app.users.len(),
                                s.app.models.len()
                            ))
                            .font(k.ty.small)
                            .color(t.muted)
                            .truncate(),
                        ),
                ),
        )
        .child(photo_actions)
        .child(name_editor);

    let connection_section = col()
        .w_full()
        .px(10.0)
        .py(6.0)
        .gap(6.0)
        .child(
            row()
                .w_full()
                .items_center()
                .justify_between()
                .child(text("Status").font(k.ty.small).color(t.muted))
                .child(
                    row()
                        .px(7.0)
                        .py(2.0)
                        .gap(5.0)
                        .items_center()
                        .radius(t.r_pill)
                        .fill(conn_bg)
                        .child(el().size(6.0, 6.0).radius(t.r_round).fill(conn_color))
                        .child(
                            text(s.app.connection.label())
                                .font(k.ty.small_medium)
                                .color(conn_color),
                        ),
                ),
        )
        .child(
            row()
                .w_full()
                .items_center()
                .justify_between()
                .gap(8.0)
                .child(text("Endpoint").font(k.ty.small).color(t.muted))
                .child(
                    text(server_url)
                        .font(k.ty.mono)
                        .color(t.text)
                        .truncate()
                        .shrink()
                        .min_w(0.0),
                ),
        )
        .child(
            row()
                .w_full()
                .items_center()
                .justify_between()
                .gap(8.0)
                .child(text("Guard").font(k.ty.small).color(t.muted))
                .child(
                    text(guard_status)
                        .key("account-guard-status")
                        .font(k.ty.small_medium)
                        .color(guard_color)
                        .truncate()
                        .shrink()
                        .min_w(0.0),
                ),
        );

    let mut body_inner = col()
        .w_full()
        .px(6.0)
        .py(6.0)
        .gap(2.0)
        .child(render_sidebar_section_label("OPERATOR", false, t))
        .child(profile_section)
        .child(el().w_full().h(1.0).fill(t.hair))
        .child(render_sidebar_section_label("SERVER", true, t))
        .child(connection_section);

    if let Some(usage) = &s.app.usage_summary {
        body_inner = body_inner.child(
            row()
                .key("account-usage-row")
                .w_full()
                .px(10.0)
                .py(4.0)
                .items_center()
                .justify_between()
                .gap(8.0)
                .child(text("Usage").font(k.ty.small).color(t.muted))
                .child(
                    text(usage)
                        .font(k.ty.mono)
                        .color(t.body)
                        .truncate()
                        .shrink()
                        .min_w(0.0),
                ),
        );
    }

    let sign_out_row = sheet_button(
        row()
            .key("account-sign-out")
            .w_full()
            .px(10.0)
            .py(7.0)
            .gap(10.0)
            .items_center()
            .radius(t.r_row)
            .fill(Color::TRANSPARENT)
            .hover_fill(k.c.hover)
            .child(
                el().w(18.0)
                    .center()
                    .child(icons::svg(&LOGOUT_ICON, 15.0, t.muted).a11y_hidden()),
            )
            .child(
                col()
                    .grow(1.0)
                    .shrink()
                    .min_w(0.0)
                    .gap(1.5)
                    .child(
                        text("Sign out")
                            .font(TextStyle::new(12.5, 540.0).lh(16.0))
                            .color(t.text)
                            .truncate(),
                    )
                    .child(
                        text("End this sign-in and forget this server's key")
                            .font(TextStyle::new(11.0, 420.0).lh(14.5))
                            .color(t.muted)
                            .truncate()
                            .a11y_hidden(),
                    ),
            ),
        "Sign out",
        false,
        k,
        |st: &mut DesktopState| st.sign_out(),
    );

    let title = "Connect / Switch Server";
    let subtitle = "Choose local or remote Pi Pocket server";
    let connect = headless::Button::new(sidebar_action_row(
        "account-connect-server",
        &icons::GLOBE,
        title,
        Some(subtitle),
        false,
        t,
    ))
    .label(title)
    .description(subtitle)
    .press_on_return(true)
    .on_press(|st: &mut DesktopState| st.run_named_action("connect"))
    .build();
    body_inner = body_inner
        .child(el().w_full().h(1.0).fill(t.hair))
        .child(render_sidebar_section_label("ACTIONS", true, t))
        .child(connect)
        .child(sign_out_row);

    if can_restart_server(s) {
        let restart_row = sheet_button(
            row()
                .key("account-restart-server")
                .w_full()
                .px(10.0)
                .py(7.0)
                .gap(10.0)
                .items_center()
                .radius(t.r_row)
                .fill(Color::TRANSPARENT)
                .hover_fill(t.err_soft)
                .child(
                    el().w(18.0)
                        .center()
                        .child(icons::svg(&icons::RELOAD, 15.0, t.err).a11y_hidden()),
                )
                .child(
                    col()
                        .grow(1.0)
                        .shrink()
                        .min_w(0.0)
                        .gap(1.5)
                        .child(
                            text("Restart Server")
                                .font(TextStyle::new(12.5, 540.0).lh(16.0))
                                .color(t.err)
                                .truncate(),
                        )
                        .child(
                            text("Running work resumes after the restart")
                                .font(TextStyle::new(11.0, 420.0).lh(14.5))
                                .color(t.muted)
                                .truncate()
                                .a11y_hidden(),
                        ),
                ),
            "Restart Server",
            false,
            k,
            |st: &mut DesktopState| st.restart_server(),
        );
        body_inner = body_inner.child(restart_row);
    }

    let body = col()
        .key("sidebar-account-scroll")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .scroll(ScrollSpec::default())
        .child(body_inner)
        .pocket_scroll_bar(k);

    col()
        .key("sidebar-account-page")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .child(header)
        .child(el().w_full().h(1.0).fill(t.hair))
        .child(body)
}

#[cfg(test)]
mod b329a_tests {
    use std::collections::HashMap;
    use std::sync::{Arc, Mutex};

    use pp_protocol::types::{PersonSummary, ServerEvent};
    use pp_protocol::{PocketClient, sse::SseLink};
    use pp_state::{ActiveModal, AppAction, ConnectionStatus, RailDestination};
    use rune::{Env, Runtime};
    use serde_json::{Value, json};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;
    use tokio::sync::{mpsc, watch};

    use crate::app_state::{DesktopState, Overlay};
    use crate::text_flow::check::assert_no_horizontal_overflow;
    use crate::worker::cmd_account::{
        MAX_AVATAR_BYTES, normalize_account_name, sign_out_worker, sniff_avatar_mime,
        validate_avatar_bytes,
    };
    use crate::worker::{BackendCommand, BackendEvent};

    /// Valid 1x1 transparent PNG image bytes.
    const SAMPLE_PNG: &[u8] = &[
        0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x48,
        0x44, 0x52, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00,
        0x00, 0x1F, 0x15, 0xC4, 0x89, 0x00, 0x00, 0x00, 0x0A, 0x49, 0x44, 0x41, 0x54, 0x78,
        0x9C, 0x63, 0x00, 0x01, 0x00, 0x00, 0x05, 0x00, 0x01, 0x0D, 0x0A, 0x2D, 0xB4, 0x00,
        0x00, 0x00, 0x00, 0x49, 0x45, 0x4E, 0x44, 0xAE, 0x42, 0x60, 0x82,
    ];

    fn api_path(rest: &str) -> String {
        format!("/{}{rest}", "api")
    }

    #[derive(Debug, Clone)]
    struct RecordedReq {
        method: String,
        target: String,
        headers: String,
        body: Vec<u8>,
    }

    async fn read_http_request(sock: &mut tokio::net::TcpStream) -> RecordedReq {
        let mut raw = Vec::new();
        let mut tmp = [0u8; 4096];
        let mut header_end = None;
        let mut content_len = 0usize;
        loop {
            let n = sock.read(&mut tmp).await.unwrap_or(0);
            if n == 0 {
                break;
            }
            raw.extend_from_slice(&tmp[..n]);
            if header_end.is_none()
                && let Some(pos) = raw.windows(4).position(|w| w == b"\r\n\r\n")
            {
                header_end = Some(pos + 4);
                let hdrs = String::from_utf8_lossy(&raw[..pos]);
                for line in hdrs.lines().skip(1) {
                    if let Some((k, v)) = line.split_once(':')
                        && k.trim().eq_ignore_ascii_case("content-length")
                    {
                        content_len = v.trim().parse().unwrap_or(0);
                    }
                }
            }
            if let Some(end) = header_end
                && raw.len() >= end + content_len
            {
                break;
            }
        }
        let end = header_end.unwrap_or(raw.len());
        let header_str = String::from_utf8_lossy(&raw[..end]).to_string();
        let first = header_str.lines().next().unwrap_or("");
        let mut parts = first.split_whitespace();
        let method = parts.next().unwrap_or("").to_string();
        let target = parts.next().unwrap_or("").to_string();
        let body = if end <= raw.len() {
            raw[end..(end + content_len).min(raw.len())].to_vec()
        } else {
            Vec::new()
        };
        RecordedReq {
            method,
            target,
            headers: header_str.to_ascii_lowercase(),
            body,
        }
    }

    async fn spawn_mock_once(
        status: &'static str,
        content_type: &'static str,
        resp_body: Vec<u8>,
    ) -> (String, tokio::task::JoinHandle<RecordedReq>) {
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let addr = listener.local_addr().expect("addr");
        let handle = tokio::spawn(async move {
            let (mut sock, _) = listener.accept().await.expect("accept");
            let req = read_http_request(&mut sock).await;
            let head = format!(
                "HTTP/1.1 {status}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                resp_body.len()
            );
            let _ = sock.write_all(head.as_bytes()).await;
            let _ = sock.write_all(&resp_body).await;
            let _ = sock.shutdown().await;
            req
        });
        (format!("http://{addr}"), handle)
    }

    async fn run_worker_cmd(client: PocketClient, cmd: BackendCommand) -> Vec<BackendEvent> {
        let events: Arc<Mutex<Vec<BackendEvent>>> = Arc::new(Mutex::new(Vec::new()));
        let emit: Arc<dyn Fn(BackendEvent) + Send + Sync> = {
            let events = events.clone();
            Arc::new(move |ev| events.lock().unwrap().push(ev))
        };
        let emit_srv: Arc<dyn Fn(ServerEvent) + Send + Sync> = {
            let emit = emit.clone();
            Arc::new(move |sev| emit(BackendEvent::Server(sev)))
        };
        crate::worker::dispatch::execute_command(
            client,
            Some("conn-b329a".into()),
            1,
            Arc::new(Mutex::new(HashMap::new())),
            cmd,
            &emit,
            &emit_srv,
        )
        .await;
        events.lock().unwrap().clone()
    }

    fn run_ui(st: DesktopState, viewport: (f32, f32)) -> Runtime<DesktopState> {
        let mut rt = Runtime::new(st, crate::ui::render_root, viewport, Env::new(true, 1.0));
        for step in 0..4 {
            rt.frame(step as f64 * 0.5);
        }
        rt
    }

    fn connected_account_state(
        role: &str,
        supervised: bool,
    ) -> (DesktopState, mpsc::UnboundedReceiver<BackendCommand>) {
        let (tx, rx) = mpsc::unbounded_channel();
        let mut st = DesktopState::new_with_demo(Some(tx), None, false);
        st.app.server_url = "http://127.0.0.1:4101".to_string();
        st.app.connection = ConnectionStatus::Connected {
            url: st.app.server_url.clone(),
        };
        st.app.connection_id = Some("conn-1".to_string());
        st.app.user.id = "u1".to_string();
        st.app.user.name = "Jordan".to_string();
        st.app.user.role = role.to_string();
        st.app.server_meta.supervised = supervised;
        st.app.users = vec![PersonSummary {
            id: "u1".to_string(),
            name: "Jordan".to_string(),
            role: role.to_string(),
            avatar: None,
            online: true,
            last_seen: Some(1_765_970_000_000),
            sessions: None,
        }];
        st.sync_account_name_from_state();
        st.app.rail_dest = RailDestination::Account;
        st.app.sidebar_folded = false;
        (st, rx)
    }

    fn find_el(rt: &Runtime<DesktopState>, key: &str) -> Option<rune::ElementInfo> {
        rt.elements()
            .into_iter()
            .find(|e| !e.exiting && e.key.as_deref() == Some(key))
    }

    #[tokio::test]
    async fn b329a_p041_save_name_sends_set_my_name() {
        assert_eq!(normalize_account_name("  Ada   Lovelace \n"), "Ada Lovelace");

        let (mut st, mut rx) = connected_account_state("owner", true);
        st.account_ui.name_edit.replace_text("  Ada   Lovelace  ");
        let mut rt = run_ui(st, (1280.0, 800.0));
        while rx.try_recv().is_ok() {}

        let save_el = find_el(&rt, "account-save-name").expect("Save name button present");
        assert_eq!(save_el.role, "button", "T-46 button role");
        assert!(save_el.focusable, "T-46 focusable");

        rt.try_click("account-save-name")
            .expect("Save name button clickable");
        rt.frame(2.5);
        rt.frame(3.0);

        // Optimistic update shows immediately in state and rendered Account card.
        assert_eq!(rt.state.app.user.name, "Ada Lovelace");
        assert_eq!(rt.state.app.users[0].name, "Ada Lovelace");
        assert_eq!(
            find_el(&rt, "account-profile-name")
                .and_then(|e| e.text)
                .as_deref(),
            Some("Ada Lovelace")
        );

        let cmd = rx.try_recv().expect("SetMyName command sent");
        match &cmd {
            BackendCommand::SetMyName { name } => assert_eq!(name, "Ada Lovelace"),
            other => panic!("expected SetMyName, got {other:?}"),
        }

        // Real HTTP round-trip against mock server verifies POST /api/me { name }.
        let (base_url, server) =
            spawn_mock_once("200 OK", "application/json", br#"{"ok":true}"#.to_vec()).await;
        let client = PocketClient::new(&base_url, "tok").expect("client");
        let events = run_worker_cmd(client, cmd).await;
        let req = server.await.expect("server req");
        assert_eq!(req.method, "POST");
        assert_eq!(req.target, api_path("/me"));
        assert!(req.headers.contains("x-pocket: 1"));
        let body: Value = serde_json::from_slice(&req.body).expect("json body");
        assert_eq!(body, json!({ "name": "Ada Lovelace" }));

        for ev in events {
            rt.update(|s, _| s.take_backend_event(ev));
        }
        assert!(!rt.state.account_ui.name_saving);

        // Subsequent SSE `users` event updates `app.user.name` and rendered UI too.
        rt.update(|s, _| {
            s.take_backend_event(BackendEvent::Server(ServerEvent::Users(vec![
                PersonSummary {
                    id: "u1".to_string(),
                    name: "Grace Hopper".to_string(),
                    role: "owner".to_string(),
                    avatar: None,
                    online: true,
                    last_seen: None,
                    sessions: None,
                },
            ])));
        });
        rt.frame(3.5);
        assert_eq!(rt.state.app.user.name, "Grace Hopper");
        assert_eq!(
            find_el(&rt, "account-profile-name")
                .and_then(|e| e.text)
                .as_deref(),
            Some("Grace Hopper")
        );
    }

    #[tokio::test]
    async fn b329a_p042_sign_out_calls_logout_and_opens_connect() {
        let (mut st, mut rx) = connected_account_state("owner", true);
        let origin_a = pp_state::normalize_origin("http://127.0.0.1:4101").unwrap();
        let origin_b = pp_state::normalize_origin("http://127.0.0.1:4102").unwrap();
        st.app.server_token = "secret-a-key-999".to_string();
        st.app
            .server_tokens
            .insert(origin_a.clone(), "secret-a-key-999".to_string());
        st.app
            .server_tokens
            .insert(origin_b.clone(), "secret-b-key-888".to_string());
        st.app.found_token_origins.insert(origin_a.clone());
        st.app.found_token_origins.insert(origin_b.clone());

        let mut rt = run_ui(st, (1280.0, 800.0));
        while rx.try_recv().is_ok() {}

        let btn = find_el(&rt, "account-sign-out").expect("Sign out button present");
        assert_eq!(btn.role, "button", "T-46 button role");
        assert!(btn.focusable, "T-46 focusable");

        rt.try_click("account-sign-out")
            .expect("Sign out button clickable");
        rt.frame(2.5);

        let cmd = rx.try_recv().expect("SignOut command sent");
        assert!(
            matches!(cmd, BackendCommand::SignOut),
            "expected SignOut, got {cmd:?}"
        );

        // Opened Connect modal for this server, forgot ONLY this server's key in memory.
        assert_eq!(rt.state.app.active_modal, Some(ActiveModal::Connect));
        assert_eq!(rt.state.app.connection, ConnectionStatus::Disconnected);
        assert_eq!(rt.state.connect_url_edit.text, "http://127.0.0.1:4101");
        assert_eq!(rt.state.connect_token_edit.text, "");
        assert_eq!(rt.state.app.server_token, "");
        assert!(
            !rt.state.app.server_tokens.contains_key(&origin_a),
            "this server's key must be forgotten"
        );
        assert!(!rt.state.app.found_token_origins.contains(&origin_a));
        assert_eq!(
            rt.state.app.server_tokens.get(&origin_b).map(String::as_str),
            Some("secret-b-key-888"),
            "other servers' keys must stay untouched"
        );
        assert!(rt.state.app.found_token_origins.contains(&origin_b));
        assert!(
            rt.state
                .app
                .notices
                .iter()
                .all(|n| !n.message.contains("secret-a-key-999") && !n.message.contains("secret-b-key-888")),
            "sign-out must never expose any key in notices"
        );

        // Verify worker sends POST /api/logout and shuts down SSE without keeping client/key.
        let (base_url, server) =
            spawn_mock_once("200 OK", "application/json", br#"{"ok":true}"#.to_vec()).await;
        let client = PocketClient::new(&base_url, "secret-a-key-999").expect("client");
        let (sd_tx, sd_rx) = watch::channel(false);
        let sse_link = SseLink::default();
        let shared_conn_id = Arc::new(Mutex::new(Some("conn-1".to_string())));
        let (ev_tx, mut ev_rx) = mpsc::unbounded_channel();
        let emit: Arc<dyn Fn(BackendEvent) + Send + Sync> = {
            let ev_tx = ev_tx.clone();
            Arc::new(move |ev| {
                let _ = ev_tx.send(ev);
            })
        };
        let emit_srv: Arc<dyn Fn(ServerEvent) + Send + Sync> = {
            let ev_tx = ev_tx.clone();
            Arc::new(move |sev| {
                let _ = ev_tx.send(BackendEvent::Server(sev));
            })
        };
        sign_out_worker(
            Some(client),
            Some(sd_tx),
            &sse_link,
            &shared_conn_id,
            &emit,
            &emit_srv,
        );

        assert!(*sd_rx.borrow(), "SSE stream must shut down on sign out");
        assert!(shared_conn_id.lock().unwrap().is_none());
        let req = server.await.expect("logout request");
        assert_eq!(req.method, "POST");
        assert_eq!(req.target, api_path("/logout"));
        assert!(req.headers.contains("x-pocket: 1"));

        let mut saw_signed_out = false;
        while let Ok(Some(ev)) =
            tokio::time::timeout(std::time::Duration::from_secs(2), ev_rx.recv()).await
        {
            if matches!(ev, BackendEvent::SignedOut) {
                saw_signed_out = true;
                break;
            }
        }
        assert!(saw_signed_out, "worker must emit SignedOut after logout");
    }

    #[tokio::test]
    async fn b329a_p043_restart_hidden_for_viewer_and_unsupervised() {
        // 1. Hidden for viewer even when supervised.
        let (st_viewer, mut rx_v) = connected_account_state("viewer", true);
        let mut rt_v = run_ui(st_viewer, (1280.0, 800.0));
        assert!(
            find_el(&rt_v, "account-restart-server").is_none(),
            "Restart Server must be hidden for viewer"
        );
        rt_v.state.restart_server();
        assert!(rx_v.try_recv().is_err());

        // 2. Hidden for guest even when supervised.
        let (st_guest, _) = connected_account_state("guest", true);
        let rt_g = run_ui(st_guest, (1280.0, 800.0));
        assert!(
            find_el(&rt_g, "account-restart-server").is_none(),
            "Restart Server must be hidden for guest"
        );

        // 3. Hidden for owner when server.supervised is false.
        let (st_unsup, mut rx_u) = connected_account_state("owner", false);
        let mut rt_u = run_ui(st_unsup, (1280.0, 800.0));
        assert!(
            find_el(&rt_u, "account-restart-server").is_none(),
            "Restart Server must be hidden when server is not supervised"
        );
        rt_u.state.restart_server();
        assert!(rx_u.try_recv().is_err());

        // 4. Shown for owner when supervised, and emits a "Restarting…" notice.
        let (st_owner, mut rx_o) = connected_account_state("owner", true);
        let mut rt_o = run_ui(st_owner, (1280.0, 800.0));
        while rx_o.try_recv().is_ok() {}

        let restart_el =
            find_el(&rt_o, "account-restart-server").expect("Restart Server shown for supervised owner");
        assert_eq!(restart_el.role, "button", "T-46 button role");
        assert!(restart_el.focusable, "T-46 focusable");

        rt_o.try_click("account-restart-server")
            .expect("Restart Server clickable");
        rt_o.frame(2.5);

        let cmd = rx_o.try_recv().expect("RestartServer dispatched");
        assert!(matches!(cmd, BackendCommand::App(AppAction::RestartServer)));

        let (base_url, server) =
            spawn_mock_once("200 OK", "application/json", br#"{"ok":true}"#.to_vec()).await;
        let client = PocketClient::new(&base_url, "tok").expect("client");
        let events = run_worker_cmd(client, cmd).await;
        let req = server.await.expect("restart request");
        assert_eq!(req.method, "POST");
        assert_eq!(req.target, api_path("/restart"));

        let has_restarting_notice = events.iter().any(|ev| {
            matches!(
                ev,
                BackendEvent::Server(ServerEvent::Notice(n))
                    if n.message.contains("Restarting…")
            )
        });
        assert!(
            has_restarting_notice,
            "RestartServer must emit a Restarting… notice, got {events:?}"
        );
    }

    #[tokio::test]
    async fn b329a_p048_avatar_upload_remove_and_pictures() {
        // Validation matches web/server limits (PNG/JPEG, max 512 KiB).
        assert_eq!(sniff_avatar_mime(SAMPLE_PNG), Some("image/png"));
        assert_eq!(sniff_avatar_mime(&[0xFF, 0xD8, 0xFF, 0xE0]), Some("image/jpeg"));
        assert_eq!(sniff_avatar_mime(b"<svg></svg>"), None);
        assert!(validate_avatar_bytes(&[]).is_err());
        assert!(validate_avatar_bytes(b"<svg></svg>").is_err());
        let mut too_big = SAMPLE_PNG.to_vec();
        too_big.resize(MAX_AVATAR_BYTES + 1, 0);
        assert!(validate_avatar_bytes(&too_big).is_err());
        assert_eq!(validate_avatar_bytes(SAMPLE_PNG), Ok("image/png"));

        let (st, mut rx) = connected_account_state("owner", true);
        let mut rt = run_ui(st, (1280.0, 800.0));
        while rx.try_recv().is_ok() {}

        let upload_el = find_el(&rt, "account-avatar-upload").expect("Upload photo button");
        assert_eq!(upload_el.role, "button", "T-46 button role");
        assert!(upload_el.focusable, "T-46 focusable");
        assert!(
            find_el(&rt, "account-avatar-remove").is_none(),
            "Remove photo is hidden before an avatar is set"
        );

        // Press Add photo -> single-file dialog with PNG/JPEG filter.
        rt.try_click("account-avatar-upload")
            .expect("Upload photo clickable");
        rt.frame(2.5);
        assert!(rt.file_dialog().is_some(), "Add photo opens file dialog");
        assert!(!rt.file_dialog_multiple(), "Add photo picks a single file");

        let tmp_png = std::env::temp_dir().join(format!(
            "ppd-b329a-avatar-{}.png",
            std::process::id()
        ));
        std::fs::write(&tmp_png, SAMPLE_PNG).expect("write temp png");
        rt.resolve_file_dialog(Some(tmp_png.clone()))
            .expect("resolve file dialog");
        rt.frame(3.0);

        let upload_cmd = rx.try_recv().expect("UploadAvatar command sent");
        match &upload_cmd {
            BackendCommand::UploadAvatar { path } => assert_eq!(path, &tmp_png),
            other => panic!("expected UploadAvatar, got {other:?}"),
        }

        let (base_url, server) =
            spawn_mock_once("200 OK", "application/json", br#"{"ok":true}"#.to_vec()).await;
        let client = PocketClient::new(&base_url, "tok").expect("client");
        let events = run_worker_cmd(client, upload_cmd).await;
        let req = server.await.expect("upload request");
        assert_eq!(req.method, "POST");
        assert_eq!(req.target, api_path("/me/avatar"));
        assert!(req.headers.contains("content-type: image/png"));
        assert_eq!(req.body, SAMPLE_PNG);
        let _ = std::fs::remove_file(&tmp_png);
        for ev in events {
            rt.update(|s, _| s.take_backend_event(ev));
        }

        // Server pushes updated `users` with avatar version -> rendering auto-requests FetchAvatar.
        let version = 1_765_970_000_001u64;
        rt.update(|s, _| {
            s.take_backend_event(BackendEvent::Server(ServerEvent::Users(vec![
                PersonSummary {
                    id: "u1".to_string(),
                    name: "Jordan".to_string(),
                    role: "owner".to_string(),
                    avatar: Some(version),
                    online: true,
                    last_seen: None,
                    sessions: None,
                },
            ])));
        });
        rt.frame(3.5);

        let fetch_cmd = rx.try_recv().expect("FetchAvatar auto-requested");
        match &fetch_cmd {
            BackendCommand::FetchAvatar {
                user_id,
                version: v,
            } => {
                assert_eq!(user_id, "u1");
                assert_eq!(*v, version);
            }
            other => panic!("expected FetchAvatar, got {other:?}"),
        }

        // Mock GET /api/avatar/u1?v=<version> -> ImageBytesReady -> cached & rendered in rail, account, people.
        let (base_url, server) =
            spawn_mock_once("200 OK", "image/png", SAMPLE_PNG.to_vec()).await;
        let client = PocketClient::new(&base_url, "tok").expect("client");
        let events = run_worker_cmd(client, fetch_cmd).await;
        let req = server.await.expect("fetch avatar request");
        assert_eq!(req.method, "GET");
        assert_eq!(req.target, api_path(&format!("/avatar/u1?v={version}")));
        for ev in events {
            rt.update(|s, _| s.take_backend_event(ev));
        }
        assert!(
            rt.state
                .decoded_images
                .contains_key(&DesktopState::avatar_image_key("u1", version)),
            "avatar must be stored in decoded_images cache"
        );

        rt.update(|s, _| s.open_overlay(Overlay::People));
        rt.frame(4.0);
        assert!(
            find_el(&rt, "rail-account-avatar-img").is_some(),
            "rail account button must show decoded avatar image"
        );
        assert!(
            find_el(&rt, "account-profile-avatar").is_some(),
            "account page must render profile avatar"
        );
        assert!(
            find_el(&rt, "person-avatar-u1").is_some(),
            "people sheet must render person avatar"
        );

        // Close People sheet and test Remove photo.
        rt.update(|s, _| s.overlay = None);
        rt.frame(4.5);
        let remove_el = find_el(&rt, "account-avatar-remove").expect("Remove photo button shown");
        assert_eq!(remove_el.role, "button", "T-46 button role");
        assert!(remove_el.focusable, "T-46 focusable");

        rt.try_click("account-avatar-remove")
            .expect("Remove photo clickable");
        rt.frame(5.0);
        let remove_cmd = rx.try_recv().expect("RemoveAvatar sent");
        assert!(matches!(remove_cmd, BackendCommand::RemoveAvatar));

        let (base_url, server) =
            spawn_mock_once("200 OK", "application/json", br#"{"ok":true}"#.to_vec()).await;
        let client = PocketClient::new(&base_url, "tok").expect("client");
        let events = run_worker_cmd(client, remove_cmd).await;
        let req = server.await.expect("delete avatar request");
        assert_eq!(req.method, "DELETE");
        assert_eq!(req.target, api_path("/me/avatar"));
        for ev in events {
            rt.update(|s, _| s.take_backend_event(ev));
        }
        rt.frame(5.5);
        assert!(
            find_el(&rt, "rail-account-avatar-img").is_none(),
            "rail falls back to initials after avatar removal"
        );
    }

    #[tokio::test]
    async fn b329a_x15_invite_sends_no_role_outside_collab() {
        // 1. Outside collaboration mode (collab absent / < 2): Role/Scope hidden, body has ONLY minutes.
        let (mut st, mut rx) = connected_account_state("owner", true);
        st.invite_role = "viewer".to_string();
        st.invite_scope_session = true;
        st.app.active_session = Some(42);
        st.invite_minutes = 60;
        st.invite_as_owner = false;
        st.open_overlay(Overlay::Invite);
        let mut rt = run_ui(st, (1280.0, 800.0));
        while rx.try_recv().is_ok() {}

        assert!(
            find_el(&rt, "invite-role-steer").is_none(),
            "Role selector must be hidden outside collaboration mode"
        );
        assert!(
            find_el(&rt, "invite-scope-all").is_none(),
            "Scope selector must be hidden outside collaboration mode"
        );

        rt.state.create_current_invite();
        let cmd = rx.try_recv().expect("CreateInvite sent");
        match &cmd {
            BackendCommand::CreateInvite {
                role,
                session,
                minutes,
            } => {
                assert_eq!(*role, None, "X-15: must not send role outside collab");
                assert_eq!(*session, None, "X-15: must not send session outside collab");
                assert_eq!(*minutes, Some(60));
            }
            other => panic!("expected CreateInvite, got {other:?}"),
        }

        let (base_url, server) = spawn_mock_once(
            "200 OK",
            "application/json",
            br#"{"code":"ABCDE12345","url":"http://127.0.0.1:4101/join","minutes":60,"grant":{"role":"guest"}}"#
                .to_vec(),
        )
        .await;
        let client = PocketClient::new(&base_url, "tok").expect("client");
        let _ = run_worker_cmd(client, cmd).await;
        let req = server.await.expect("invite request");
        assert_eq!(req.method, "POST");
        assert_eq!(req.target, api_path("/invite"));
        let body: Value = serde_json::from_slice(&req.body).expect("invite json");
        assert_eq!(
            body,
            json!({ "minutes": 60 }),
            "X-15: wire payload outside collab must contain only minutes"
        );

        // 2. Inside collaboration mode (server.collab == 2): Role/Scope shown and sent.
        rt.update(|s, _| {
            s.app
                .server_meta
                .extra
                .insert("collab".to_string(), json!(2));
        });
        rt.frame(2.5);
        assert!(
            find_el(&rt, "invite-role-steer").is_some(),
            "Role selector must show in collaboration mode"
        );
        rt.state.create_current_invite();
        let collab_cmd = rx.try_recv().expect("collab CreateInvite sent");
        match &collab_cmd {
            BackendCommand::CreateInvite {
                role,
                session,
                minutes,
            } => {
                assert_eq!(role.as_deref(), Some("viewer"));
                assert_eq!(*session, Some(42));
                assert_eq!(*minutes, Some(60));
            }
            other => panic!("expected CreateInvite, got {other:?}"),
        }

        // 3. Owner device pairing sends only { role: "owner" }.
        rt.state.invite_as_owner = true;
        rt.state.create_current_invite();
        let owner_cmd = rx.try_recv().expect("owner CreateInvite sent");
        match owner_cmd {
            BackendCommand::CreateInvite {
                role,
                session,
                minutes,
            } => {
                assert_eq!(role.as_deref(), Some("owner"));
                assert_eq!(session, None);
                assert_eq!(minutes, None);
            }
            other => panic!("expected CreateInvite, got {other:?}"),
        }
    }

    #[test]
    fn b329a_account_and_people_layout_no_horizontal_overflow() {
        let (mut st, _rx) = connected_account_state("owner", true);
        st.app.user.name = "Alexandria Montgomery-Fitzgerald-Longname".to_string();
        st.app.server_url = "https://very-long-hostname-for-pi-pocket-server.example.com:8787".to_string();
        st.app.users[0].name = st.app.user.name.clone();
        st.app.users[0].avatar = Some(1_765_970_000_001);
        st.app.users.push(PersonSummary {
            id: "u2".to_string(),
            name: "Bartholomew Collaborator With A Very Long Display Name".to_string(),
            role: "viewer".to_string(),
            avatar: None,
            online: false,
            last_seen: Some(1_765_960_000_000),
            sessions: Some(vec![101, 102]),
        });
        st.sync_account_name_from_state();

        // Standard width (1280x800) Account page.
        let rt = run_ui(st, (1280.0, 800.0));
        assert_no_horizontal_overflow(&rt, "sidebar-account-page", "b329a account 1280x800");
        assert_no_horizontal_overflow(&rt, "rail", "b329a rail 1280x800");
        let new_keys = [
            "account-avatar-upload",
            "account-avatar-remove",
            "account-save-name",
            "account-sign-out",
            "account-restart-server",
        ];
        let a11y_issues: Vec<_> = rt
            .a11y_audit()
            .into_iter()
            .filter(|i| {
                i.key
                    .as_deref()
                    .is_some_and(|k| new_keys.contains(&k))
            })
            .map(|i| format!("{:?} {}", i.rule, i.detail))
            .collect();
        assert!(
            a11y_issues.is_empty(),
            "new T-46 account controls must pass a11y_audit cleanly: {a11y_issues:?}"
        );

        // Narrow sidebar (220px) Account page.
        let (mut st_narrow, _rx2) = connected_account_state("owner", true);
        st_narrow.app.user.name = "Alexandria Montgomery-Fitzgerald-Longname".to_string();
        st_narrow.app.users[0].avatar = Some(1_765_970_000_001);
        st_narrow.sync_account_name_from_state();
        st_narrow.sidebar_pane.set_width(220.0);
        let rt_narrow = run_ui(st_narrow, (1024.0, 720.0));
        assert_no_horizontal_overflow(
            &rt_narrow,
            "sidebar-account-page",
            "b329a account narrow sidebar",
        );

        // People sheet with avatars.
        let (mut st_people, _rx3) = connected_account_state("owner", true);
        st_people.app.users.push(PersonSummary {
            id: "u2".to_string(),
            name: "Elena Collaborator".to_string(),
            role: "guest".to_string(),
            avatar: None,
            online: true,
            last_seen: None,
            sessions: None,
        });
        st_people.open_overlay(Overlay::People);
        let rt_people = run_ui(st_people, (1280.0, 800.0));
        assert_no_horizontal_overflow(&rt_people, "people-modal", "b329a people sheet");

        // Invite sheet (outside collab & in collab).
        let (mut st_inv, _rx4) = connected_account_state("owner", true);
        st_inv.open_overlay(Overlay::Invite);
        let rt_inv = run_ui(st_inv, (1280.0, 800.0));
        assert_no_horizontal_overflow(&rt_inv, "invite-modal", "b329a invite sheet non-collab");
    }

    fn t141_is_descendant(elements: &[rune::ElementInfo], idx: usize, ancestor: usize) -> bool {
        let mut cur = Some(idx);
        while let Some(i) = cur {
            if i == ancestor {
                return true;
            }
            cur = elements.get(i).and_then(|e| e.parent);
        }
        false
    }

    #[inline(never)]
    fn t141_account_guard_texts(enabled: bool, available: bool, label: &str) -> Vec<String> {
        let (mut st, _rx) = connected_account_state("owner", true);
        st.app.guard = pp_protocol::types::GuardStatus {
            enabled,
            available,
            ready: false,
            detail: None,
            mode: None,
            model: None,
            extra: HashMap::new(),
        };
        let rt = run_ui(st, (1280.0, 800.0));
        assert_no_horizontal_overflow(&rt, "sidebar-account-page", label);
        let elements = rt.elements();
        let page_idx = elements
            .iter()
            .position(|e| !e.exiting && e.key.as_deref() == Some("sidebar-account-page"))
            .expect("sidebar-account-page must be rendered");
        elements
            .iter()
            .enumerate()
            .filter(|(i, e)| !e.exiting && t141_is_descendant(&elements, *i, page_idx))
            .filter_map(|(_, e)| e.text.clone())
            .collect()
    }

    #[inline(never)]
    fn t141_assert_account_guard_colors() {
        let (st, _rx) = connected_account_state("owner", true);
        let k = crate::theme_kit::build_kit_cached_for_state(&st);
        let t = k.ext::<crate::theme_kit::PocketTokens>();
        let mk = |enabled, available, mode: Option<&str>| pp_protocol::types::GuardStatus {
            enabled,
            available,
            ready: false,
            mode: mode.map(str::to_string),
            ..Default::default()
        };
        assert_eq!(
            super::account_guard_status(&mk(true, true, None), &t),
            ("Active".to_string(), t.ok)
        );
        assert_eq!(
            super::account_guard_status(&mk(true, true, Some("strict")), &t),
            ("Active · strict".to_string(), t.ok)
        );
        assert_eq!(
            super::account_guard_status(&mk(true, false, None), &t),
            ("Failed to load".to_string(), t.err)
        );
        assert_eq!(
            super::account_guard_status(&mk(false, true, None), &t),
            ("Off".to_string(), t.warn)
        );
        assert_eq!(
            super::account_guard_status(&mk(false, false, None), &t),
            ("Not installed".to_string(), t.muted)
        );
    }

    #[test]
    fn t141_account_guard_status_tells_active_from_failed() {
        // Active: enabled = true, available = true, ready = false (as server sends it).
        let active_texts = t141_account_guard_texts(true, true, "t141 account guard active");
        assert!(
            active_texts.iter().any(|t| t == "Active"),
            "T-141: active guard must show 'Active' in Account overview; got {active_texts:?}"
        );
        assert!(
            !active_texts
                .iter()
                .any(|t| t.to_ascii_lowercase().contains("failed")),
            "T-141: active guard must not show failed text; got {active_texts:?}"
        );
        assert!(
            !active_texts.iter().any(|t| t.contains("Enabled ·")),
            "T-141: active guard must not show stale 'Enabled ·' text; got {active_texts:?}"
        );

        // Failed: enabled = true, available = false, ready = false.
        let failed_texts = t141_account_guard_texts(true, false, "t141 account guard failed");
        assert!(
            failed_texts.iter().any(|t| t == "Failed to load"),
            "T-141: failed guard must show 'Failed to load' in Account overview; got {failed_texts:?}"
        );
        assert!(
            !failed_texts
                .iter()
                .any(|t| t.to_ascii_lowercase().contains("active")),
            "T-141: failed guard must not say 'active'; got {failed_texts:?}"
        );

        // Installed but off: enabled = false, available = true, ready = false.
        let off_texts = t141_account_guard_texts(false, true, "t141 account guard off");
        assert!(
            off_texts.iter().any(|t| t == "Off"),
            "T-141: installed-but-off guard must show 'Off' in Account overview; got {off_texts:?}"
        );
        assert!(
            !off_texts
                .iter()
                .any(|t| t.to_ascii_lowercase().contains("active")
                    || t.to_ascii_lowercase().contains("failed")),
            "T-141: off guard must not say active or failed; got {off_texts:?}"
        );

        // Not installed: enabled = false, available = false, ready = false.
        let missing_texts =
            t141_account_guard_texts(false, false, "t141 account guard not installed");
        assert!(
            missing_texts.iter().any(|t| t == "Not installed"),
            "T-141: not-installed guard must show 'Not installed' in Account overview; got {missing_texts:?}"
        );
        assert!(
            !missing_texts
                .iter()
                .any(|t| t == "Off"
                    || t.to_ascii_lowercase().contains("active")
                    || t.to_ascii_lowercase().contains("failed")),
            "T-141: not-installed guard must be distinct from off/active/failed; got {missing_texts:?}"
        );

        t141_assert_account_guard_colors();
    }
}
