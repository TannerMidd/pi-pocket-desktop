use std::sync::Arc;

use pp_protocol::{PocketClient, ServerEvent};

use super::{BackendCommand, BackendEvent};

/// Runs the memory `BackendCommand`s of the `tools.memory_schedules` lane (`EditMemory`).
pub(super) async fn handle(
    client: PocketClient,
    emit: &Arc<dyn Fn(BackendEvent) + Send + Sync>,
    emit_srv: &Arc<dyn Fn(ServerEvent) + Send + Sync>,
    cmd: BackendCommand,
) -> Result<(), pp_protocol::ProtocolError> {
    match cmd {
        BackendCommand::EditMemory {
            conv_id,
            lesson_id,
            text,
            pending_all,
        } => match client.edit_memory(conv_id, &lesson_id, &text).await {
            Ok(lesson) => {
                emit(BackendEvent::MemoryEdited { conv_id, lesson });
                if let Ok(view) = client.get_memory(conv_id, pending_all).await {
                    emit_srv(ServerEvent::MemoryLoaded {
                        conversation_id: conv_id,
                        view,
                    });
                }
                Ok(())
            }
            Err(err) => {
                emit(BackendEvent::MemoryEditFailed {
                    conv_id,
                    lesson_id,
                    error: super::user_facing_error(&err),
                });
                Err(err)
            }
        },
        other => unreachable!("cmd_memory got a command of another area: {other:?}"),
    }
}
