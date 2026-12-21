//! The server's themes in Appearance (P-051, P-052, P-053), as `web/sheets/appearance.js` offers them:
//! the theme folders, their colors, Duplicate, Edit with Pi, Remove, their fonts, and the owner's
//! default for new browsers.

use pp_protocol::types::ThemeFontsChange;
use pp_state::{
    BASE_SERVER_THEME, ServerTheme, THEME_CODE_FONTS, THEME_TEXT_FONTS, ThemeDefault, ThemeLook,
    palette_by_id, server_palette, split_palette_id, theme_default_of, theme_font_name,
    web_palette_id,
};
use rune::{El, TextEdit, Tx, col, el, row, text};
use rune_kit::{Kit, TextInput};

use crate::app_state::DesktopState;
use crate::text_flow::TextFlow;
use crate::theme_kit::PocketTokens;
use crate::ui::sheets_settings::widgets::{
    badge_pill, choice_pill, compact_btn, sheet_button, toggle_row,
};
use crate::worker::BackendCommand;

/// Maximum length of a duplicated theme name (`maxlength="60"` in `web/sheets/appearance.js`).
const DUPLICATE_NAME_MAX: usize = 60;

fn clamp_duplicate_name(raw: &str) -> String {
    raw.chars().take(DUPLICATE_NAME_MAX).collect()
}

/// The state of the server themes section of Appearance.
#[derive(Debug, Default)]
pub(crate) struct ThemeUiState {
    pub(crate) text_size_edit: Option<TextEdit>,
    /// The server theme whose tools show (P-051).
    pub(crate) open: Option<String>,
    /// The server theme whose Remove waits for a second press.
    pub(crate) remove_confirm: Option<String>,
    /// The server theme whose Duplicate name form is open (`from` theme id, X-179).
    pub(crate) duplicate_from: Option<String>,
    /// Text edit for the new theme's name in the Duplicate form (max 60 chars, X-179).
    pub(crate) duplicate_edit: TextEdit,
    /// Active custom server look id, when a stylesheet server theme is chosen (X-181).
    pub(crate) server_look: Option<String>,
    /// The server themes (id, rev) whose stylesheets were asked for (X-35).
    pub(crate) css_requested: std::collections::HashSet<(String, Option<String>)>,
}

/// The palette the desktop starts with (web `DEFAULT_COLORS`, `pocket-neutral`).
const DEFAULT_COLORS: &str = "pocket-neutral";

impl DesktopState {
    /// The person may change the server's themes: the owner (or a local demo with no role).
    pub(crate) fn is_theme_owner(&self) -> bool {
        let role = self.app.user.role.trim();
        role.is_empty() || role.eq_ignore_ascii_case("owner")
    }

    /// The server theme by id, when the server listed it.
    pub(crate) fn server_theme(&self, id: &str) -> Option<&ServerTheme> {
        self.app
            .server_themes
            .as_deref()?
            .iter()
            .find(|theme| theme.id == id)
    }

    /// The server's default for new browsers (`server.themeDefault`), if the owner set one.
    pub(crate) fn theme_default(&self) -> Option<ThemeDefault> {
        theme_default_of(&self.app.server_meta.extra)
    }

    /// The active custom server look, when chosen and still usable with stylesheets (X-181).
    pub(crate) fn active_server_look(&self) -> Option<&ServerTheme> {
        let id = self.theme_ui.server_look.as_deref()?;
        self.server_theme(id)
            .filter(|theme| theme.usable && !theme.css.is_empty())
    }

    /// The active look id: the chosen server look when still usable, else the built-in look.
    pub(crate) fn active_look_id(&self) -> &str {
        self.active_server_look()
            .map_or_else(|| self.app.look.id(), |theme| theme.id.as_str())
    }

    /// Display label of the active look (built-in or custom server look).
    pub(crate) fn active_look_label(&self) -> &str {
        self.active_server_look()
            .map_or_else(|| self.app.look.label(), ServerTheme::display_name)
    }

    /// Switches to a server look by id (T-75 / X-181), matching web `chooseLook`: built-in looks
    /// go through `choose_look`; a usable stylesheet server theme becomes the active server look
    /// on top of Pocket chrome, bringing its own colors if it has any or keeping the active
    /// palette when stylesheet-only.
    pub(crate) fn choose_server_look(&mut self, id: &str) {
        if let Some(builtin) = ThemeLook::from_id(id) {
            self.choose_look(builtin);
            return;
        }
        if self.theme_ui.server_look.as_deref() == Some(id) {
            return;
        }
        let Some(theme) = self.server_theme(id).cloned() else {
            return;
        };
        if !theme.usable || theme.css.is_empty() {
            return;
        }
        self.app.look = ThemeLook::Pocket;
        self.theme_ui.server_look = Some(theme.id.clone());
        self.request_theme_stylesheets();
        if theme.has_palette() {
            self.select_theme_id(theme.id);
        } else {
            self.save_prefs();
        }
    }

    /// Opens the inline Duplicate name form pre-filled with `My <display_name>` (max 60, X-179).
    pub(crate) fn open_duplicate_theme(&mut self, from: &str, display_name: &str) {
        self.theme_ui.remove_confirm = None;
        self.theme_ui.duplicate_from = Some(from.to_string());
        let default_name = clamp_duplicate_name(&format!("My {display_name}"));
        self.theme_ui.duplicate_edit.replace_text(&default_name);
    }

    /// Closes the inline Duplicate name form without creating a copy (X-179).
    pub(crate) fn cancel_duplicate_theme(&mut self) {
        self.theme_ui.duplicate_from = None;
    }

    /// Enforces the 60-character limit on the Duplicate theme name input (X-179).
    pub(crate) fn clamp_duplicate_edit(&mut self) {
        if self.theme_ui.duplicate_edit.text.chars().count() > DUPLICATE_NAME_MAX {
            let clamped = clamp_duplicate_name(&self.theme_ui.duplicate_edit.text);
            self.theme_ui.duplicate_edit.replace_text(&clamped);
        }
    }

    /// Submits the Duplicate theme name form if non-empty (capped at 60 chars, X-179).
    pub(crate) fn submit_duplicate_theme(&mut self, from: &str, colors_only: bool) {
        let name = clamp_duplicate_name(self.theme_ui.duplicate_edit.text.trim());
        if name.is_empty() {
            return;
        }
        self.theme_ui.duplicate_from = None;
        self.send_command(BackendCommand::DuplicateTheme {
            from: from.to_string(),
            name,
            colors_only,
        });
    }

    /// The theme and colors in use here, as the server knows them (web `DefaultTools`): a look the
    /// server does not list as usable is Pocket, and the colors are in the web app's ids.
    pub(crate) fn theme_default_here(&self) -> ThemeDefault {
        let look_id = self.active_look_id();
        let look = if self
            .server_theme(look_id)
            .is_some_and(|theme| theme.usable)
        {
            look_id.to_string()
        } else {
            BASE_SERVER_THEME.to_string()
        };
        let colors = if self.theme_id == "desktop" && self.app.desktop_theme.is_none() {
            "tokyo-night".to_string()
        } else {
            web_palette_id(&self.theme_id).to_string()
        };
        ThemeDefault { look, colors }
    }

    /// A theme and colors in words (web `DefaultTools` `name`): a theme with its own colors is named
    /// once, and other colors follow "with".
    pub(crate) fn theme_default_name(&self, choice: &ThemeDefault) -> String {
        let look_name = self.server_theme(&choice.look).map_or_else(
            || {
                if choice.look == BASE_SERVER_THEME {
                    "Pocket".to_string()
                } else {
                    choice.look.clone()
                }
            },
            |theme| theme.display_name().to_string(),
        );
        let base = split_palette_id(&choice.colors).map_or(choice.colors.as_str(), |(b, _)| b);
        if base == choice.look {
            return look_name;
        }
        let colors_name = if choice.colors == "desktop" {
            "the desktop's colors".to_string()
        } else if let Some((_, def)) = palette_by_id(&choice.colors) {
            def.name.to_string()
        } else if let Some(pal) = self
            .app
            .server_themes
            .as_deref()
            .and_then(|themes| server_palette(themes, &choice.colors, false))
        {
            pal.name
        } else {
            choice.colors.clone()
        };
        format!("{look_name} with {colors_name}")
    }

    /// Makes the theme and colors in use here the default for new browsers (P-053, owner only).
    pub(crate) fn use_theme_default_here(&mut self) {
        if !self.is_theme_owner() {
            return;
        }
        let here = self.theme_default_here();
        let message = format!(
            "Browsers that have not chosen start with {}.",
            self.theme_default_name(&here)
        );
        self.send_command(BackendCommand::SetThemeDefault {
            choice: Some((here.look, here.colors)),
            message,
        });
    }

    /// Removes the default for new browsers: they start with Pocket again (owner only).
    pub(crate) fn reset_theme_default(&mut self) {
        if !self.is_theme_owner() {
            return;
        }
        self.send_command(BackendCommand::SetThemeDefault {
            choice: None,
            message: "Browsers that have not chosen start with Pocket.".to_string(),
        });
    }

    /// Uses a server theme's colors (P-051). A theme with no colors changes nothing.
    pub(crate) fn use_server_theme(&mut self, id: &str) {
        if self.server_theme(id).is_some_and(ServerTheme::has_palette) {
            self.select_theme_id(id);
        }
    }

    /// Asks once for the stylesheets of each listed usable theme with stylesheets (X-35, X-181),
    /// skipping the base `pocket` theme unless it carries custom colors: their `--o-*` tokens win
    /// over the active palette, as in the web app.
    pub(crate) fn request_theme_stylesheets(&mut self) {
        let Some(themes) = self.app.server_themes.as_deref() else {
            return;
        };
        let mut sheets = Vec::new();
        for theme in themes
            .iter()
            .filter(|theme| theme.usable && (theme.has_palette() || theme.id != BASE_SERVER_THEME))
        {
            let paths = theme.stylesheet_paths();
            let key = (theme.id.clone(), theme.rev.clone());
            if paths.is_empty() || self.theme_ui.css_requested.contains(&key) {
                continue;
            }
            sheets.push((theme.id.clone(), theme.rev.clone(), paths));
        }
        if sheets.is_empty() {
            return;
        }
        for (id, rev, _) in &sheets {
            self.theme_ui.css_requested.insert((id.clone(), rev.clone()));
        }
        self.send_command(BackendCommand::LoadThemeStylesheets { sheets });
    }

    /// Keeps the stylesheet tokens of each theme whose files are still the ones that were read.
    pub(crate) fn apply_theme_stylesheet_tokens(
        &mut self,
        tokens: Vec<(String, Option<String>, pp_state::CssTokens)>,
    ) {
        let Some(themes) = self.app.server_themes.as_mut() else {
            return;
        };
        for (id, rev, found) in tokens {
            if let Some(theme) = themes
                .iter_mut()
                .find(|theme| theme.id == id && theme.rev == rev)
            {
                theme.css_tokens = found;
            }
        }
    }

    /// The owner made a theme: say so, open its tools, and use its colors (or look) when usable.
    pub(crate) fn on_theme_made(&mut self, id: String, name: String) {
        self.app.push_notice("info", format!("Made “{name}”."));
        self.theme_ui.duplicate_from = None;
        if self.server_theme(&id).is_some_and(ServerTheme::has_palette) {
            self.use_server_theme(&id);
        } else if self
            .server_theme(&id)
            .is_some_and(|theme| theme.usable && !theme.css.is_empty())
        {
            self.choose_server_look(&id);
        }
        self.theme_ui.open = Some(id);
    }

    /// Removes a theme of the owner's after a second press; colors or look in use from it go back
    /// to the app's own (web `ColorsTools` and `LookTools` `remove`).
    pub(crate) fn remove_server_theme(&mut self, id: &str) {
        if self.theme_ui.remove_confirm.as_deref() != Some(id) {
            self.theme_ui.remove_confirm = Some(id.to_string());
            return;
        }
        self.theme_ui.remove_confirm = None;
        if self.theme_ui.duplicate_from.as_deref() == Some(id) {
            self.theme_ui.duplicate_from = None;
        }
        if self.theme_ui.server_look.as_deref() == Some(id) {
            self.theme_ui.server_look = None;
        }
        if split_palette_id(&self.theme_id).is_some_and(|(base, _)| base == id) {
            self.select_theme_id("pocket-dark");
        }
        if self.theme_ui.open.as_deref() == Some(id) {
            self.theme_ui.open = None;
        }
        self.send_command(BackendCommand::DeleteTheme {
            theme_id: id.to_string(),
        });
    }
}

/// The "Themes on this server" section: one row for each theme folder, the open theme's tools, and
/// the owner's default for new browsers. `None` before the server listed its themes.
pub(super) fn render_server_themes(s: &DesktopState, k: &Kit, t: &PocketTokens) -> Option<El> {
    let themes = s.app.server_themes.as_deref()?;
    let owner = s.is_theme_owner();
    let mut list = col().key("server-themes").w_full().gap(12.0);
    for theme in themes {
        list = list.child(theme_row(s, theme, owner, k, t));
    }
    if themes.is_empty() {
        list = list.child(
            text("This server has no themes.")
                .font(k.ty.ui)
                .color(t.muted),
        );
    }
    let mut section = col()
        .w_full()
        .gap(12.0)
        .child(
            text(format!("THEMES ON THIS SERVER ({})", themes.len()))
                .font(k.ty.ui_medium)
                .color(t.muted),
        )
        .child(list);
    if owner {
        section = section.child(default_tools(s, k, t));
    }
    Some(section)
}

fn theme_row(s: &DesktopState, theme: &ServerTheme, owner: bool, k: &Kit, t: &PocketTokens) -> El {
    let id = theme.id.clone();
    let open = s.theme_ui.open.as_deref() == Some(theme.id.as_str());
    let colors_in_use = split_palette_id(&s.theme_id).is_some_and(|(base, _)| base == theme.id)
        && theme.has_palette();
    let look_in_use = s.active_look_id() == theme.id && !theme.css.is_empty();
    let in_use = colors_in_use || look_in_use;

    let mut badges = row().gap(5.0).items_center().flex_wrap();
    if in_use {
        badges = badges.child(badge_pill("In use", t.brand, t.brand_soft, k, t));
    }
    if theme.built_in {
        badges = badges.child(badge_pill("built in", t.muted, t.well, k, t));
    }
    if theme.colors.is_some() {
        badges = badges.child(badge_pill(
            if theme.is_pair() {
                "light and dark"
            } else {
                "own colors"
            },
            t.muted,
            t.well,
            k,
            t,
        ));
    }

    let mut head = col()
        .key(format!("server-theme-{}", theme.id))
        .w_full()
        .gap(6.0)
        .px(14.0)
        .py(12.0)
        .radius(k.ext::<pp_design::DesignTokens>().radius.card)
        .fill(if open { t.brand_soft } else { t.well })
        .border(1.0, if open { t.brand.alpha(0.35) } else { t.hair })
        .hover_fill(k.c.hover)
        .child(
            row()
                .w_full()
                .gap(12.0)
                .items_center()
                .child(
                    text(theme.display_name().to_string())
                        .font(k.ty.body_medium)
                        .color(t.text)
                        .truncate()
                        .fluid(),
                )
                .child(badges.a11y_hidden()),
        );
    if let Some(description) = theme.description.as_deref().filter(|d| !d.trim().is_empty()) {
        head = head.child(
            text(description.to_string())
                .font(k.ty.ui)
                .color(t.muted)
                .flow()
                .a11y_hidden(),
        );
    }
    if let Some(problem) = theme.problem.as_deref().filter(|p| !p.trim().is_empty()) {
        head = head.child(
            text(problem.to_string())
                .font(k.ty.ui)
                .color(t.warn)
                .flow()
                .a11y_hidden(),
        );
    }
    let head = sheet_button(
        head,
        theme.display_name().to_string(),
        false,
        k,
        move |st: &mut DesktopState| {
            st.theme_ui.remove_confirm = None;
            st.theme_ui.duplicate_from = None;
            st.theme_ui.open = if st.theme_ui.open.as_deref() == Some(id.as_str()) {
                None
            } else {
                Some(id.clone())
            };
        },
    );

    let mut block = col().w_full().gap(12.0).child(head);
    if open {
        block = block.child(theme_tools(s, theme, owner, colors_in_use, look_in_use, k, t));
    }
    block
}

fn theme_tools(
    s: &DesktopState,
    theme: &ServerTheme,
    owner: bool,
    colors_in_use: bool,
    look_in_use: bool,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let mut buttons = row().w_full().gap(12.0).items_center().flex_wrap();
    if theme.has_palette() {
        if colors_in_use {
            buttons = buttons.child(badge_pill("Its colors are in use", t.brand, t.brand_soft, k, t));
        } else {
            let id = theme.id.clone();
            buttons = buttons.child(compact_btn(
                format!("server-theme-use-{}", theme.id),
                "Use its colors",
                k,
                t,
                move |st: &mut DesktopState| st.use_server_theme(&id),
            ));
        }
    } else if theme.usable && !theme.css.is_empty() {
        if look_in_use {
            buttons = buttons.child(badge_pill("This look is in use", t.brand, t.brand_soft, k, t));
        } else {
            let id = theme.id.clone();
            buttons = buttons.child(compact_btn(
                format!("server-theme-use-{}", theme.id),
                "Use this look",
                k,
                t,
                move |st: &mut DesktopState| st.choose_server_look(&id),
            ));
        }
    }
    let duplicating =
        owner && theme.usable && s.theme_ui.duplicate_from.as_deref() == Some(theme.id.as_str());
    if owner && theme.usable && !duplicating {
        let from = theme.id.clone();
        let display_name = theme.display_name().to_string();
        buttons = buttons.child(compact_btn(
            format!("server-theme-duplicate-{}", theme.id),
            "Duplicate",
            k,
            t,
            move |st: &mut DesktopState| {
                st.open_duplicate_theme(&from, &display_name);
            },
        ));
    }
    if owner && !theme.built_in {
        let id = theme.id.clone();
        buttons = buttons.child(compact_btn(
            format!("server-theme-edit-{}", theme.id),
            "Edit with Pi",
            k,
            t,
            move |st: &mut DesktopState| {
                st.send_command(BackendCommand::EditThemeWithPi {
                    theme_id: id.clone(),
                });
            },
        ));
        let id = theme.id.clone();
        let confirming = s.theme_ui.remove_confirm.as_deref() == Some(theme.id.as_str());
        buttons = buttons.child(compact_btn(
            format!("server-theme-remove-{}", theme.id),
            if confirming { "Remove: press again" } else { "Remove" },
            k,
            t,
            move |st: &mut DesktopState| st.remove_server_theme(&id),
        ));
    }

    let mut tools = col()
        .key(format!("server-theme-tools-{}", theme.id))
        .w_full()
        .gap(12.0)
        .pl(12.0)
        .child(buttons);
    if duplicating {
        let from_sub = theme.id.clone();
        let from_save = theme.id.clone();
        let colors_only = theme.is_colors_only();
        let blank = s.theme_ui.duplicate_edit.text.trim().is_empty();
        let name_input = TextInput::new(&s.theme_ui.duplicate_edit)
            .label("The new theme's name")
            .placeholder("Theme name")
            .width(None)
            .height(40.0)
            .autofocus()
            .on_edit(|st: &mut DesktopState| &mut st.theme_ui.duplicate_edit)
            .on_change(|st: &mut DesktopState, _tx: &mut Tx| {
                st.clamp_duplicate_edit();
            })
            .on_submit(move |st: &mut DesktopState, _tx: &mut Tx| {
                st.submit_duplicate_theme(&from_sub, colors_only);
            })
            .build(k);
        let save_body = row()
            .key(format!("server-theme-duplicate-save-{}", theme.id))
            .px(10.0)
            .min_h(38.0)
            .items_center()
            .radius(t.r_control)
            .fill(t.brand_fill)
            .child(text("Save").font(k.ty.ui_medium).color(t.brand_fill_ink));
        let save_btn = sheet_button(
            save_body,
            "Save",
            blank,
            k,
            move |st: &mut DesktopState| {
                st.submit_duplicate_theme(&from_save, colors_only);
            },
        );
        let cancel_btn = compact_btn(
            format!("server-theme-duplicate-cancel-{}", theme.id),
            "Cancel",
            k,
            t,
            |st: &mut DesktopState| st.cancel_duplicate_theme(),
        );
        tools = tools.child(
            row()
                .key(format!("server-theme-duplicate-form-{}", theme.id))
                .w_full()
                .min_w(0.0)
                .gap(12.0)
                .items_center()
                .child(
                    el().key(format!("server-theme-duplicate-input-{}", theme.id))
                        .grow(1.0)
                        .shrink()
                        .min_w(0.0)
                        .child(name_input),
                )
                .child(save_btn)
                .child(cancel_btn),
        );
    }
    if owner && s.theme_ui.remove_confirm.as_deref() == Some(theme.id.as_str()) {
        tools = tools.child(
            text("Its folder moves to themes/.removed/ in the data folder, so you can get it back from there.")
                .font(k.ty.ui)
                .color(t.muted)
                .flow(),
        );
    }
    if owner && theme.usable {
        tools = tools.child(font_tools(theme, k, t));
    }
    tools
}

/// The theme's fonts (web `FontTools`, P-052): a theme of the owner's can change them; one that
/// comes with the app shows them.
fn font_tools(theme: &ServerTheme, k: &Kit, t: &PocketTokens) -> El {
    let set = theme.typography.clone().unwrap_or_default();
    let sans = set.sans.as_deref();
    let mono = set.mono.as_deref();
    let title = text(format!("Fonts for {}", theme.display_name()))
        .font(k.ty.ui_medium)
        .color(t.muted)
        .truncate()
        .fluid();
    let mut tools = col()
        .key(format!("server-theme-fonts-{}", theme.id))
        .w_full()
        .gap(12.0)
        .child(title);
    if theme.built_in {
        let line = format!(
            "Text font: {} · Code font: {} · Ligatures: {}",
            theme_font_name(&THEME_TEXT_FONTS, sans),
            theme_font_name(&THEME_CODE_FONTS, mono),
            if set.ligatures { "On" } else { "Off" }
        );
        return tools.child(text(line).font(k.ty.ui).color(t.muted).flow());
    }
    let own = set.own.clone().unwrap_or_default();
    tools = tools
        .child(font_menu(
            theme,
            "Text font",
            &THEME_TEXT_FONTS,
            sans,
            own.sans.as_deref(),
            true,
            k,
            t,
        ))
        .child(font_menu(
            theme,
            "Code font",
            &THEME_CODE_FONTS,
            mono,
            own.mono.as_deref(),
            false,
            k,
            t,
        ));
    let id = theme.id.clone();
    let on = set.ligatures;
    tools = tools.child(toggle_row(
        format!("server-theme-ligatures-{}", theme.id),
        "Ligatures",
        "Joined letters in code, such as => and !=",
        on,
        k,
        t,
        move |st: &mut DesktopState| {
            st.send_command(BackendCommand::SetThemeFonts {
                theme_id: id.clone(),
                change: ThemeFontsChange {
                    ligatures: Some(Some(!on)),
                    ..ThemeFontsChange::default()
                },
            });
        },
    ));
    // Web `save({ ligatures: null })`: the ligatures go back to what the theme's own stylesheets set.
    let id = theme.id.clone();
    tools.child(row().w_full().child(compact_btn(
        format!("server-theme-ligatures-own-{}", theme.id),
        "Theme's own ligatures",
        k,
        t,
        move |st: &mut DesktopState| {
            st.send_command(BackendCommand::SetThemeFonts {
                theme_id: id.clone(),
                change: ThemeFontsChange {
                    ligatures: Some(None),
                    ..ThemeFontsChange::default()
                },
            });
        },
    )))
}

/// The change that sets one font menu: `Some(family)`, or `None` for the theme's own (`null`).
fn font_change(text_font: bool, family: Option<String>) -> ThemeFontsChange {
    if text_font {
        ThemeFontsChange {
            sans: Some(family),
            ..ThemeFontsChange::default()
        }
    } else {
        ThemeFontsChange {
            mono: Some(family),
            ..ThemeFontsChange::default()
        }
    }
}

/// One font menu (web `FontTools` `menu`): the app's fonts, and a family of the theme's own that
/// the list does not have (web `custom`), which sends `null` to go back to it.
#[allow(clippy::too_many_arguments)]
fn font_menu(
    theme: &ServerTheme,
    label: &str,
    fonts: &[(&'static str, &'static str)],
    current: Option<&str>,
    own: Option<&str>,
    text_font: bool,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let which = if text_font { "sans" } else { "mono" };
    let theirs = [current, own]
        .into_iter()
        .flatten()
        .find(|family| !fonts.iter().any(|(css, _)| css == family));
    let theirs_chosen = theirs.is_some() && current == theirs;
    let chosen = current.unwrap_or(fonts[0].0);
    let mut pills = row().w_full().gap(5.0).flex_wrap();
    for (css, name) in fonts {
        let id = theme.id.clone();
        let family = (*css).to_string();
        pills = pills.child(choice_pill(
            format!("server-theme-font-{}-{which}-{css}", theme.id),
            name,
            !theirs_chosen && *css == chosen,
            k,
            t,
            move |st: &mut DesktopState| {
                st.send_command(BackendCommand::SetThemeFonts {
                    theme_id: id.clone(),
                    change: font_change(text_font, Some(family.clone())),
                });
            },
        ));
    }
    if let Some(theirs) = theirs {
        let id = theme.id.clone();
        pills = pills.child(choice_pill(
            format!("server-theme-font-{}-{which}-own", theme.id),
            theirs,
            theirs_chosen,
            k,
            t,
            move |st: &mut DesktopState| {
                st.send_command(BackendCommand::SetThemeFonts {
                    theme_id: id.clone(),
                    change: font_change(text_font, None),
                });
            },
        ));
    }
    col()
        .w_full()
        .gap(4.0)
        .child(text(label.to_string()).font(k.ty.ui).color(t.muted))
        .child(pills)
}

/// The owner's default for new browsers (web `DefaultTools`, P-053).
fn default_tools(s: &DesktopState, k: &Kit, t: &PocketTokens) -> El {
    let current = s.theme_default();
    let here = s.theme_default_here();
    let same = match &current {
        Some(current) => *current == here,
        None => here.look == BASE_SERVER_THEME && here.colors == DEFAULT_COLORS,
    };
    let note = match &current {
        Some(current) => format!("For new browsers: {}.", s.theme_default_name(current)),
        None => format!(
            "New browsers start with {}.",
            s.theme_default_name(&ThemeDefault {
                look: BASE_SERVER_THEME.to_string(),
                colors: DEFAULT_COLORS.to_string(),
            })
        ),
    };
    let mut tools = row()
        .key("theme-default-tools")
        .w_full()
        .gap(12.0)
        .items_center()
        .flex_wrap()
        .child(
            el().grow(1.0)
                .min_w(0.0)
                .child(text(note).font(k.ty.ui).color(t.muted).flow()),
        );
    if !same {
        tools = tools.child(
            compact_btn(
                "theme-default-use",
                "Use these for new browsers",
                k,
                t,
                |st: &mut DesktopState| st.use_theme_default_here(),
            )
            .min_w(24.0)
            .min_h(38.0)
            .justify_center(),
        );
    }
    if current.is_some() {
        tools = tools.child(
            compact_btn(
                "theme-default-reset",
                "Reset",
                k,
                t,
                |st: &mut DesktopState| st.reset_theme_default(),
            )
            .min_w(24.0)
            .min_h(38.0)
            .justify_center(),
        );
    }
    tools
}

#[cfg(test)]
mod b329b_tests {
    use std::sync::Arc;
    use std::time::Duration;

    use pp_protocol::types::{ServerEvent, ThemeInfo};
    use rune::{Env, Runtime};
    use tokio::sync::mpsc::{UnboundedReceiver, unbounded_channel};

    use crate::app_state::DesktopState;
    use crate::text_flow::check::assert_no_horizontal_overflow;
    use crate::theme_kit::PocketTheme;
    use crate::worker::{BackendCommand, BackendEvent};

    /// A body of `GET /api/themes` in the shape of the web app's `Themes.list(true)`: the app's own
    /// look, a pair of colors only, and a stylesheet theme of the owner's with fonts and a long text.
    const THEMES: &str = r##"[
      {"id": "pocket", "name": "Pocket", "builtIn": true, "css": ["/themes/pocket/r1/theme.css"],
       "fonts": [], "rev": "r1", "usable": true},
      {"id": "cat", "name": "Cat", "builtIn": false, "css": [],
       "colors": {"mode": "dark", "background": "#1e1e2e", "foreground": "#cdd6f4", "accent": "#89b4fa"},
       "colorsLight": {"mode": "light", "background": "#eff1f5", "foreground": "#4c4f69", "accent": "#1e66f5"},
       "fonts": [], "typography": {"ligatures": false}, "rev": "c1", "usable": true},
      {"id": "reader", "name": "Reader", "builtIn": false, "css": ["/themes/reader/x1/theme.css"],
       "colors": {"background": "#202020", "foreground": "#e0e0e0", "accent": "#c08040"},
       "description": "A_long_description_with_no_space_that_must_wrap_inside_its_row_and_never_run_past_the_edge_of_the_Appearance_window_at_all",
       "fonts": [], "typography": {"sans": "Pocket Inter", "mono": "Pocket Iosevka", "ligatures": true},
       "rev": "x1", "usable": true}
    ]"##;

    fn state(role: &str) -> (DesktopState, UnboundedReceiver<BackendCommand>) {
        let mut st = DesktopState::default();
        st.apply_scene("appearance");
        st.app.demo_mode = false;
        st.set_prefs_saver_for_test(Duration::from_secs(3600), Arc::new(|_| Ok(())));
        let (tx, rx) = unbounded_channel();
        st.cmd_tx = Some(tx);
        st.app.user.role = role.to_string();
        let list: Vec<ThemeInfo> = serde_json::from_str(THEMES).expect("the theme list parses");
        st.apply_backend_event(BackendEvent::Server(ServerEvent::Themes(list)));
        (st, rx)
    }

    fn run(st: DesktopState) -> Runtime<DesktopState> {
        let mut rt = Runtime::new(st, crate::ui::render_root, (1280.0, 800.0), Env::new(true, 1.0));
        for step in 0..4 {
            rt.frame(f64::from(step) * 0.5);
        }
        rt
    }

    fn has_key(rt: &Runtime<DesktopState>, key: &str) -> bool {
        rt.elements()
            .iter()
            .any(|e| !e.exiting && e.key.as_deref() == Some(key))
    }

    fn drain(rx: &mut UnboundedReceiver<BackendCommand>) -> Vec<BackendCommand> {
        let mut out = Vec::new();
        while let Ok(cmd) = rx.try_recv() {
            out.push(cmd);
        }
        out
    }

    #[test]
    fn b329b_p051_theme_list_and_apply() {
        let (st, mut rx) = state("owner");
        let mut rt = run(st);
        for id in ["pocket", "cat", "reader"] {
            assert!(has_key(&rt, &format!("server-theme-{id}")), "a row for the theme `{id}`");
        }
        // The pair adds three palettes to the Colors grid, as web `folderPaletteIds`.
        for id in ["cat", "cat@dark", "cat@light", "reader"] {
            assert!(has_key(&rt, &format!("pal-card-{id}")), "a card for the palette `{id}`");
        }
        assert_no_horizontal_overflow(&rt, "server-themes", "server theme rows");
        let click_visible = |rt: &mut Runtime<DesktopState>, key: &str| {
            rt.update(|_, tx| tx.scroll_center_in_instant("settings-workspace-scroll", key));
            rt.frame(0.5);
            rt.click(key);
        };

        click_visible(&mut rt, "server-theme-cat");
        assert_eq!(rt.state.theme_ui.open.as_deref(), Some("cat"));
        click_visible(&mut rt, "server-theme-use-cat");
        assert_eq!(rt.state.theme_id, "cat");
        let theme = PocketTheme::from_state(&rt.state);
        assert_eq!(theme.spec.bg, 0x1e1e2e, "the theme's dark colors are in use");
        assert_eq!(theme.name, "Cat");

        // A stylesheet theme with colors: its stylesheet is asked for once (X-35).
        let asked: Vec<_> = drain(&mut rx)
            .into_iter()
            .filter_map(|cmd| match cmd {
                BackendCommand::LoadThemeStylesheets { sheets } => Some(sheets),
                _ => None,
            })
            .collect();
        assert_eq!(
            asked,
            vec![vec![(
                "reader".to_string(),
                Some("x1".to_string()),
                vec!["/themes/reader/x1/theme.css".to_string()]
            )]]
        );

        // The owner's tools of a theme of their own: Duplicate, Edit with Pi, Remove, and fonts.
        click_visible(&mut rt, "server-theme-reader");
        for key in [
            "server-theme-use-reader",
            "server-theme-duplicate-reader",
            "server-theme-edit-reader",
            "server-theme-remove-reader",
            "server-theme-fonts-reader",
        ] {
            assert!(has_key(&rt, key), "the tool `{key}`");
        }
        assert_no_horizontal_overflow(&rt, "server-themes", "the open theme's tools");
        click_visible(&mut rt, "server-theme-duplicate-reader");
        click_visible(&mut rt, "server-theme-duplicate-save-reader");
        let made = drain(&mut rx);
        assert!(
            made.iter().any(|cmd| matches!(
                cmd,
                BackendCommand::DuplicateTheme { from, name, colors_only: false }
                    if from == "reader" && name == "My Reader"
            )),
            "Duplicate asks for a name and Save asks the server for a copy: {made:?}"
        );

        // The `themes` event replaces the list: a removed theme goes.
        let list: Vec<ThemeInfo> = serde_json::from_str(THEMES).unwrap();
        let kept: Vec<ThemeInfo> = list.into_iter().filter(|t| t.id != "reader").collect();
        rt.state
            .apply_backend_event(BackendEvent::Server(ServerEvent::Themes(kept)));
        rt.invalidate();
        rt.frame(10.0);
        assert!(!has_key(&rt, "server-theme-reader"));
    }

    #[test]
    fn b329b_x35_stylesheet_tokens_change_the_theme_colors() {
        let (mut st, _rx) = state("owner");
        st.use_server_theme("reader");
        assert_eq!(PocketTheme::from_state(&st).spec.bg, 0x202020);
        let css = ":root { --o-bg: #102030; --o-accent: #ff0000; }\n@media (x) { :root { --o-bg: #ffffff; } }";
        st.apply_backend_event(BackendEvent::ThemeStylesheetsLoaded {
            tokens: vec![(
                "reader".into(),
                Some("x1".into()),
                pp_state::parse_css_tokens(css),
            )],
        });
        let theme = PocketTheme::from_state(&st);
        assert_eq!(theme.spec.bg, 0x102030, "the stylesheet's `--o-bg` wins over colors.toml");
    }

    #[test]
    fn b329b_p053_default_for_everyone_only_for_owner() {
        let (mut st, mut rx) = state("owner");
        st.select_theme_id("gruvbox");
        drain(&mut rx);
        let mut rt = run(st);
        assert!(has_key(&rt, "theme-default-tools"));
        rt.update(|_, tx| tx.scroll_center_in_instant("settings-workspace-scroll", "theme-default-use"));
        rt.frame(1.0);
        rt.click("theme-default-use");
        let sent = drain(&mut rx);
        assert!(
            sent.iter().any(|cmd| matches!(
                cmd,
                BackendCommand::SetThemeDefault { choice: Some((look, colors)), message }
                    if look == "pocket" && colors == "gruvbox"
                        && message == "Browsers that have not chosen start with Pocket with Gruvbox."
            )),
            "the owner sets the default: {sent:?}"
        );

        // The desktop-only palette id goes to the server as the web id.
        rt.state.select_theme_id("pocket-dark");
        assert_eq!(rt.state.theme_default_here().colors, "pocket-neutral");

        let (mut guest, mut rx) = state("guest");
        guest.select_theme_id("gruvbox");
        guest.theme_ui.open = Some("cat".into());
        drain(&mut rx);
        let mut rt = run(guest);
        assert!(!has_key(&rt, "theme-default-tools"), "only the owner sees the default");
        assert!(has_key(&rt, "server-theme-use-cat"), "a guest can use a theme's colors");
        assert!(!has_key(&rt, "server-theme-duplicate-cat"), "only the owner changes themes");
        rt.state.use_theme_default_here();
        rt.state.reset_theme_default();
        assert!(
            !drain(&mut rx)
                .iter()
                .any(|cmd| matches!(cmd, BackendCommand::SetThemeDefault { .. })),
            "a person who is not the owner sends no default"
        );
    }

    /// The change that one press in the open theme's font tools sends, as JSON.
    fn fonts_sent(
        rt: &mut Runtime<DesktopState>,
        rx: &mut UnboundedReceiver<BackendCommand>,
        key: &str,
    ) -> serde_json::Value {
        drain(rx);
        rt.update(|_, tx| tx.scroll_into_view_in("settings-workspace-scroll", key));
        rt.frame(0.5);
        rt.click(key);
        let sent: Vec<_> = drain(rx)
            .into_iter()
            .filter_map(|cmd| match cmd {
                BackendCommand::SetThemeFonts { theme_id, change } if theme_id == "reader" => {
                    Some(serde_json::to_value(&change).expect("the change serializes"))
                }
                _ => None,
            })
            .collect();
        assert_eq!(sent.len(), 1, "`{key}` sends one fonts change: {sent:?}");
        sent[0].clone()
    }

    #[test]
    fn t79_x177_theme_own_font_buttons_send_null() {
        let (mut st, mut rx) = state("owner");
        // The theme's own stylesheet sets a family that the menu does not offer (web `custom`).
        for theme in st.app.server_themes.iter_mut().flatten() {
            if theme.id == "reader" {
                let set = theme.typography.get_or_insert_with(Default::default);
                set.sans = Some("Literata".into());
                set.own = Some(pp_state::ServerThemeOwnFonts {
                    sans: Some("Literata".into()),
                    mono: None,
                });
            }
        }
        st.theme_ui.open = Some("reader".into());
        let mut rt = run(st);
        assert_eq!(
            fonts_sent(&mut rt, &mut rx, "server-theme-ligatures-own-reader"),
            serde_json::json!({"ligatures": null}),
            "Theme's own sends `ligatures: null`"
        );
        assert_eq!(
            fonts_sent(&mut rt, &mut rx, "server-theme-font-reader-sans-own"),
            serde_json::json!({"sans": null}),
            "the theme's own family in the menu sends `sans: null`"
        );
        assert_eq!(
            fonts_sent(&mut rt, &mut rx, "server-theme-font-reader-sans-Pocket Sans"),
            serde_json::json!({"sans": "Pocket Sans"}),
        );
        assert_eq!(
            fonts_sent(&mut rt, &mut rx, "server-theme-ligatures-reader"),
            serde_json::json!({"ligatures": false}),
        );
        assert_no_horizontal_overflow(&rt, "server-themes", "the font tools");
    }
}

#[cfg(test)]
mod t80_tests {
    use std::sync::Arc;
    use std::time::Duration;

    use pp_protocol::types::{ServerEvent, ThemeInfo};
    use rune::{Env, Key, KeyEvent, Mods, Runtime};
    use tokio::sync::mpsc::{UnboundedReceiver, unbounded_channel};

    use crate::app_state::DesktopState;
    use crate::text_flow::check::assert_no_horizontal_overflow;
    use crate::worker::{BackendCommand, BackendEvent};

    const THEMES: &str = r##"[
      {"id": "pocket", "name": "Pocket", "builtIn": true, "css": ["/themes/pocket/r1/theme.css"],
       "fonts": [], "rev": "r1", "usable": true},
      {"id": "reader", "name": "Reader", "builtIn": false, "css": ["/themes/reader/x1/theme.css"],
       "colors": {"background": "#202020", "foreground": "#e0e0e0", "accent": "#c08040"},
       "fonts": [], "rev": "x1", "usable": true}
    ]"##;

    fn make_state() -> (DesktopState, UnboundedReceiver<BackendCommand>) {
        let mut st = DesktopState::default();
        st.apply_scene("appearance");
        st.app.demo_mode = false;
        st.set_prefs_saver_for_test(Duration::from_secs(3600), Arc::new(|_| Ok(())));
        let (tx, rx) = unbounded_channel();
        st.cmd_tx = Some(tx);
        st.app.user.role = "owner".to_string();
        let list: Vec<ThemeInfo> = serde_json::from_str(THEMES).expect("the theme list parses");
        st.apply_backend_event(BackendEvent::Server(ServerEvent::Themes(list)));
        (st, rx)
    }

    fn run(st: DesktopState) -> Runtime<DesktopState> {
        let mut rt = Runtime::new(st, crate::ui::render_root, (1280.0, 800.0), Env::new(true, 1.0));
        for step in 0..4 {
            rt.frame(f64::from(step) * 0.5);
        }
        rt
    }

    fn has_key(rt: &Runtime<DesktopState>, key: &str) -> bool {
        rt.elements()
            .iter()
            .any(|e| !e.exiting && e.key.as_deref() == Some(key))
    }

    fn drain(rx: &mut UnboundedReceiver<BackendCommand>) -> Vec<BackendCommand> {
        let mut out = Vec::new();
        while let Ok(cmd) = rx.try_recv() {
            out.push(cmd);
        }
        out
    }

    #[inline(never)]
    fn click_visible(rt: &mut Runtime<DesktopState>, key: &str) {
        rt.update(|_, tx| tx.scroll_center_in_instant("settings-workspace-scroll", key));
        rt.frame(0.5);
        rt.click(key);
    }

    #[inline(never)]
    fn scenario_duplicate_default_cancel_and_custom_name() {
        let (st, mut rx) = make_state();
        let mut rt = run(st);
        drain(&mut rx);

        click_visible(&mut rt, "server-theme-reader");
        rt.frame(2.5);
        click_visible(&mut rt, "server-theme-duplicate-reader");
        rt.frame(3.0);

        let sent_immediately = drain(&mut rx);
        assert!(
            !sent_immediately
                .iter()
                .any(|cmd| matches!(cmd, BackendCommand::DuplicateTheme { .. })),
            "X-179: pressing Duplicate must ask for a name instead of copying immediately: {sent_immediately:?}"
        );
        for key in [
            "server-theme-duplicate-input-reader",
            "server-theme-duplicate-save-reader",
            "server-theme-duplicate-cancel-reader",
        ] {
            assert!(has_key(&rt, key), "X-179: duplicate form must render `{key}`");
        }
        assert_no_horizontal_overflow(&rt, "server-themes", "duplicate name form");

        // Cancel closes the form without sending DuplicateTheme.
        click_visible(&mut rt, "server-theme-duplicate-cancel-reader");
        rt.frame(3.5);
        assert!(
            !has_key(&rt, "server-theme-duplicate-input-reader"),
            "X-179: Cancel must close the duplicate form"
        );
        assert!(
            !drain(&mut rx)
                .iter()
                .any(|cmd| matches!(cmd, BackendCommand::DuplicateTheme { .. })),
            "X-179: Cancel must not send DuplicateTheme"
        );

        // Re-open Duplicate and save default `My Reader`.
        click_visible(&mut rt, "server-theme-duplicate-reader");
        rt.frame(4.0);
        click_visible(&mut rt, "server-theme-duplicate-save-reader");
        rt.frame(4.5);
        let sent_default = drain(&mut rx);
        assert!(
            sent_default.iter().any(|cmd| matches!(
                cmd,
                BackendCommand::DuplicateTheme { from, name, colors_only: false }
                    if from == "reader" && name == "My Reader"
            )),
            "X-179: Save with default name sends `My Reader`: {sent_default:?}"
        );
        assert!(
            !has_key(&rt, "server-theme-duplicate-input-reader"),
            "X-179: form closes after Save"
        );
    }

    #[inline(never)]
    fn scenario_duplicate_custom_and_max_60_and_blank() {
        let (st, mut rx) = make_state();
        let mut rt = run(st);
        drain(&mut rx);

        click_visible(&mut rt, "server-theme-reader");
        rt.frame(2.5);
        click_visible(&mut rt, "server-theme-duplicate-reader");
        rt.frame(3.0);

        // Select all & clear -> blank name must disable Save and send nothing.
        rt.key(KeyEvent {
            key: Key::Command('a'),
            mods: Mods::CMD,
        });
        rt.key(KeyEvent {
            key: Key::Backspace,
            mods: Mods::NONE,
        });
        rt.frame(3.5);
        let save_el = rt
            .elements()
            .into_iter()
            .find(|e| !e.exiting && e.key.as_deref() == Some("server-theme-duplicate-save-reader"))
            .expect("save button exists");
        assert!(
            save_el.disabled,
            "X-179: Save button must be disabled when name is empty"
        );
        click_visible(&mut rt, "server-theme-duplicate-save-reader");
        rt.frame(4.0);
        assert!(
            !drain(&mut rx)
                .iter()
                .any(|cmd| matches!(cmd, BackendCommand::DuplicateTheme { .. })),
            "X-179: blank name must not send DuplicateTheme"
        );

        // Type 75 characters -> must clamp to 60 characters max.
        let over_limit = "A".repeat(75);
        rt.key(KeyEvent {
            key: Key::Text(over_limit),
            mods: Mods::NONE,
        });
        rt.frame(4.5);
        click_visible(&mut rt, "server-theme-duplicate-save-reader");
        rt.frame(5.0);
        let sent_clamped = drain(&mut rx);
        let expected_60 = "A".repeat(60);
        assert!(
            sent_clamped.iter().any(|cmd| matches!(
                cmd,
                BackendCommand::DuplicateTheme { from, name, colors_only: false }
                    if from == "reader" && *name == expected_60
            )),
            "X-179: duplicate name must be capped at 60 characters: {sent_clamped:?}"
        );
    }

    #[test]
    fn t80_x179_duplicate_asks_name() {
        scenario_duplicate_default_cancel_and_custom_name();
        scenario_duplicate_custom_and_max_60_and_blank();
    }
}
