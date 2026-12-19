//! The server themes of Appearance (P-051, P-052, P-053, X-35): the list, the owner's theme
//! actions, and the `--o-*` tokens of the themes' stylesheets.

use std::sync::Arc;

use pp_protocol::{PocketClient, ServerEvent};

use super::{BackendCommand, BackendEvent};

/// Runs the `BackendCommand`s of the server themes.
pub(super) async fn handle(
    client: PocketClient,
    emit: &Arc<dyn Fn(BackendEvent) + Send + Sync>,
    emit_srv: &Arc<dyn Fn(ServerEvent) + Send + Sync>,
    cmd: BackendCommand,
) -> Result<(), pp_protocol::ProtocolError> {
    match cmd {
        BackendCommand::LoadServerThemes => {
            let themes = client.get_themes().await?;
            emit_srv(ServerEvent::Themes(themes));
        }
        BackendCommand::LoadThemeStylesheets { sheets } => {
            let mut tokens = Vec::with_capacity(sheets.len());
            for (id, rev, paths) in sheets {
                let mut found = Vec::new();
                for path in paths {
                    // A stylesheet that does not load adds no tokens, as in the web app.
                    if let Ok(css) = client.get_text(&path).await {
                        found.extend(pp_state::parse_css_tokens(&css));
                    }
                }
                tokens.push((id, rev, found));
            }
            emit(BackendEvent::ThemeStylesheetsLoaded { tokens });
        }
        BackendCommand::FetchThemeWallpaper { stamp } => {
            let key = format!("wallpaper:{stamp}");
            match client.fetch_theme_wallpaper().await {
                Ok(bytes) if !bytes.is_empty() => {
                    emit(BackendEvent::ImageBytesReady { key, bytes });
                }
                _ => {
                    emit(BackendEvent::ImageFetchFailed { key });
                }
            }
        }
        BackendCommand::SetThemeDefault { choice, message } => {
            client
                .set_default_theme(
                    choice
                        .as_ref()
                        .map(|(look, colors)| (look.as_str(), colors.as_str())),
                )
                .await?;
            emit(BackendEvent::ThemeNotice { message });
        }
        BackendCommand::DuplicateTheme {
            from,
            name,
            colors_only,
        } => {
            let id = client.duplicate_theme(&from, &name, colors_only).await?;
            // The server lists the new theme a moment after it answers: ask for the list now.
            let themes = client.get_themes().await?;
            emit_srv(ServerEvent::Themes(themes));
            emit(BackendEvent::ThemeMade {
                id,
                name,
                colors_only,
            });
        }
        BackendCommand::SetThemeFonts { theme_id, change } => {
            client.set_theme_fonts(&theme_id, &change).await?;
            let themes = client.get_themes().await?;
            emit_srv(ServerEvent::Themes(themes));
        }
        BackendCommand::EditThemeWithPi { theme_id } => {
            let edit = client.get_theme_edit(&theme_id).await?;
            let conv_id = client.create_session(Some(&edit.cwd), None, false).await?;
            emit(BackendEvent::ThemeEditOpened {
                conv_id,
                draft: edit.draft,
            });
            emit(BackendEvent::SwitchedToNewSession(conv_id));
        }
        BackendCommand::DeleteTheme { theme_id } => {
            client.delete_theme(&theme_id).await?;
            let themes = client.get_themes().await?;
            emit_srv(ServerEvent::Themes(themes));
        }
        other => unreachable!("cmd_themes got a command of another area: {other:?}"),
    }
    Ok(())
}
