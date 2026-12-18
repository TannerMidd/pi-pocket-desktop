use std::sync::Arc;

use pp_protocol::types::NoticeEvent;
use pp_protocol::{PocketClient, ServerEvent};

use super::{BackendCommand, BackendEvent, user_facing_error};

/// Runs the `BackendCommand`s of the `settings.providers` lane (`DiscoverCustomModels`,
/// `CreateCustomProvider`, `UpdateCustomProvider`; P-169, P-170, P-171).
pub(super) async fn handle(
    client: PocketClient,
    emit: &Arc<dyn Fn(BackendEvent) + Send + Sync>,
    emit_srv: &Arc<dyn Fn(ServerEvent) + Send + Sync>,
    cmd: BackendCommand,
) -> Result<(), pp_protocol::ProtocolError> {
    match cmd {
        BackendCommand::DiscoverCustomModels {
            base_url,
            api_key,
            saved_id,
        } => match client
            .discover_custom_models(&base_url, api_key.as_deref(), saved_id.as_deref())
            .await
        {
            Ok(models) => {
                emit(BackendEvent::CustomModelsDiscovered { models });
            }
            Err(err) => {
                emit(BackendEvent::CustomModelsDiscoverFailed {
                    error: user_facing_error(&err),
                });
            }
        },
        BackendCommand::CreateCustomProvider { input } => {
            match client.create_custom_provider_with(&input).await {
                Ok(saved) => {
                    if let Ok(custom) = client.get_custom_providers().await {
                        emit_srv(ServerEvent::CustomProvidersLoaded(custom));
                    }
                    let count = saved.models.len();
                    let noun = if count == 1 { "model" } else { "models" };
                    emit_srv(ServerEvent::Notice(NoticeEvent {
                        level: "info".into(),
                        message: format!("{}: {count} {noun} saved.", saved.name),
                        link: None,
                        server_origin: super::server_origin_of(client.base_url()),
                    }));
                    emit(BackendEvent::CustomProviderSaved { id: saved.id });
                }
                Err(err) => {
                    emit(BackendEvent::CustomProviderSaveFailed {
                        error: user_facing_error(&err),
                    });
                }
            }
        }
        BackendCommand::UpdateCustomProvider { id, input } => {
            match client.update_custom_provider(&id, &input).await {
                Ok(saved) => {
                    if let Ok(custom) = client.get_custom_providers().await {
                        emit_srv(ServerEvent::CustomProvidersLoaded(custom));
                    }
                    let count = saved.models.len();
                    let noun = if count == 1 { "model" } else { "models" };
                    emit_srv(ServerEvent::Notice(NoticeEvent {
                        level: "info".into(),
                        message: format!("{}: {count} {noun} saved.", saved.name),
                        link: None,
                        server_origin: super::server_origin_of(client.base_url()),
                    }));
                    emit(BackendEvent::CustomProviderSaved { id: saved.id });
                }
                Err(err) => {
                    emit(BackendEvent::CustomProviderSaveFailed {
                        error: user_facing_error(&err),
                    });
                }
            }
        }
        other => unreachable!("cmd_providers got a command of another area: {other:?}"),
    }
    Ok(())
}
