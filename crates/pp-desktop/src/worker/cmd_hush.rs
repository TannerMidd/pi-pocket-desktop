use std::sync::Arc;
use std::time::{Duration, Instant};

use pp_protocol::{PocketClient, ProtocolError};

use super::{BackendCommand, BackendEvent, user_facing_error};

/// How long setup waits for an extension's routes to start answering after enabling it
/// (`web/pocket-models.js` `LOAD_MS`).
const EXTENSION_LOAD_WAIT: Duration = Duration::from_secs(20);
const EXTENSION_LOAD_POLL: Duration = Duration::from_millis(250);

fn is_not_found(err: &ProtocolError) -> bool {
    matches!(err, ProtocolError::Api { status: 404, .. })
}

async fn enable_and_wait_pippen(
    client: &PocketClient,
) -> Result<pp_protocol::types::LocalModelStatus, ProtocolError> {
    let _ = client
        .set_extension_enabled("pippen-voice.ts", true)
        .await?;
    let deadline = Instant::now() + EXTENSION_LOAD_WAIT;
    loop {
        match client.pippen_voice_status().await {
            Ok(status) => return Ok(status),
            Err(err) if is_not_found(&err) && Instant::now() < deadline => {
                tokio::time::sleep(EXTENSION_LOAD_POLL).await;
            }
            Err(err) => return Err(err),
        }
    }
}

async fn enable_and_wait_hush(
    client: &PocketClient,
) -> Result<pp_protocol::types::HushStatus, ProtocolError> {
    let _ = client.set_extension_enabled("hush.ts", true).await?;
    let deadline = Instant::now() + EXTENSION_LOAD_WAIT;
    loop {
        match client.hush_status().await {
            Ok(status) => return Ok(status),
            Err(err) if is_not_found(&err) && Instant::now() < deadline => {
                tokio::time::sleep(EXTENSION_LOAD_POLL).await;
            }
            Err(err) => return Err(err),
        }
    }
}

/// Runs the `extensions.hush` lane: Pocket Models local model routes (Hush dictation,
/// Pippen voice TTS, and Pulse Nano local classifier status, setup, removal, and Hush tier).
///
/// A failed request emits the server's sentence for the sheet and returns the error so the
/// worker records it. None of these commands names a conversation.
pub(super) async fn handle(
    client: PocketClient,
    emit: &Arc<dyn Fn(BackendEvent) + Send + Sync>,
    cmd: BackendCommand,
) -> Result<(), ProtocolError> {
    match cmd {
        BackendCommand::LoadLocalClassifier
        | BackendCommand::SetupLocalClassifier
        | BackendCommand::RemoveLocalClassifier => {
            let result = match cmd {
                BackendCommand::LoadLocalClassifier => client.get_local_classifier().await,
                BackendCommand::SetupLocalClassifier => client.setup_local_classifier().await,
                BackendCommand::RemoveLocalClassifier => client.remove_local_classifier().await,
                _ => unreachable!(),
            };
            return match result {
                Ok(status) => {
                    emit(BackendEvent::LocalClassifierLoaded(Box::new(status)));
                    Ok(())
                }
                Err(err) => {
                    emit(BackendEvent::LocalClassifierFailed {
                        error: user_facing_error(&err),
                    });
                    Err(err)
                }
            };
        }
        BackendCommand::LoadPippenStatus
        | BackendCommand::PippenSetup
        | BackendCommand::PippenRemove => {
            let result = match cmd {
                BackendCommand::LoadPippenStatus => client.pippen_voice_status().await,
                BackendCommand::PippenSetup => match client.pippen_voice_setup().await {
                    Ok(status) => Ok(status),
                    Err(err) if is_not_found(&err) => {
                        let status = enable_and_wait_pippen(&client).await?;
                        if matches!(status.state.as_str(), "missing" | "failed")
                            || (status.state == "ready" && status.update_available)
                        {
                            client.pippen_voice_setup().await
                        } else {
                            Ok(status)
                        }
                    }
                    Err(err) => Err(err),
                },
                BackendCommand::PippenRemove => client.pippen_voice_remove().await,
                _ => unreachable!(),
            };
            return match result {
                Ok(status) => {
                    emit(BackendEvent::PippenStatusLoaded(Box::new(status)));
                    Ok(())
                }
                Err(err)
                    if matches!(cmd, BackendCommand::LoadPippenStatus) && is_not_found(&err) =>
                {
                    emit(BackendEvent::PippenUnavailable);
                    Ok(())
                }
                Err(err) => {
                    emit(BackendEvent::PippenFailed {
                        error: user_facing_error(&err),
                    });
                    Err(err)
                }
            };
        }
        _ => {}
    }

    let result = match cmd {
        BackendCommand::LoadHushStatus => client.hush_status().await,
        BackendCommand::HushSetup => match client.hush_setup().await {
            Ok(status) => Ok(status),
            Err(err) if is_not_found(&err) => {
                let status = enable_and_wait_hush(&client).await?;
                if matches!(status.model.state.as_str(), "missing" | "failed")
                    || (status.model.state == "ready" && status.model.update_available)
                {
                    client.hush_setup().await
                } else {
                    Ok(status)
                }
            }
            Err(err) => Err(err),
        },
        BackendCommand::HushRemove => client.hush_remove().await,
        BackendCommand::HushSetTier { tier } => match client.hush_set_tier(&tier).await {
            Ok(_) => client.hush_status().await,
            Err(err) => Err(err),
        },
        _ => return Ok(()),
    };

    match result {
        Ok(status) => {
            emit(BackendEvent::HushStatusLoaded(Box::new(status)));
            Ok(())
        }
        Err(err) => {
            emit(BackendEvent::HushFailed {
                error: user_facing_error(&err),
            });
            Err(err)
        }
    }
}
