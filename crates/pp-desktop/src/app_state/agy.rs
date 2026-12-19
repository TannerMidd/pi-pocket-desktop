//! Antigravity (`agy`) run viewer state and step merging.

use pp_protocol::types::{AgyStepsResponse, ConversationId};


/// Viewer state for inspecting and steering an Antigravity (`agy`) run.
#[derive(Debug, Clone)]
pub struct AgyRunViewerState {
    pub conv_id: ConversationId,
    pub run_id: String,
    pub steps: Option<AgyStepsResponse>,
    pub raw_mode: bool,
    pub raw_output: Option<String>,
    pub steer_draft: String,
}

/// Merges an incoming [`AgyStepsResponse`] into an existing viewer snapshot.
/// When `incoming.fresh` is `true` (or the generation changed / no snapshot exists yet),
/// replaces the step list cleanly; otherwise updates matching steps by `key`, appends
/// new ones, and keeps steps ordered by `seq`.
pub fn merge_agy_steps_response(
    slot: &mut Option<AgyStepsResponse>,
    mut incoming: AgyStepsResponse,
) {
    let replace = incoming.fresh
        || slot
            .as_ref()
            .is_none_or(|prev| !incoming.r#gen.is_empty() && prev.r#gen != incoming.r#gen);

    if replace {
        sort_agy_steps(&mut incoming.steps);
        *slot = Some(incoming);
        return;
    }

    let Some(prev) = slot.as_mut() else {
        sort_agy_steps(&mut incoming.steps);
        *slot = Some(incoming);
        return;
    };

    for step in incoming.steps {
        let key = step.get("key").and_then(serde_json::Value::as_str);
        if let Some(k) = key
            && let Some(existing) = prev
                .steps
                .iter_mut()
                .find(|s| s.get("key").and_then(serde_json::Value::as_str) == Some(k))
        {
            *existing = step;
        } else {
            prev.steps.push(step);
        }
    }
    sort_agy_steps(&mut prev.steps);

    prev.r#gen = incoming.r#gen;
    prev.rev = incoming.rev;
    prev.fresh = false;
    prev.more = incoming.more;
    prev.gone = incoming.gone;
    if incoming.earlier.is_some() {
        prev.earlier = incoming.earlier;
    }
    if incoming.brief.is_some() {
        prev.brief = incoming.brief;
    }
    prev.meta = incoming.meta;
    prev.steer = incoming.steer;
    prev.steers = incoming.steers;
    prev.run = incoming.run;
}

fn sort_agy_steps(steps: &mut [serde_json::Value]) {
    steps.sort_by_key(|s| {
        s.get("seq")
            .and_then(serde_json::Value::as_u64)
            .unwrap_or(u64::MAX)
    });
}

pub(super) fn format_agy_diff_value(diff: &serde_json::Value) -> String {
    let state = diff
        .get("state")
        .and_then(serde_json::Value::as_str)
        .unwrap_or("");
    match state {
        "clean" => "#info:No changes against HEAD.".to_string(),
        "missing" => "#info:The file is not there now.".to_string(),
        "no-git" => "#info:Not a git repository.".to_string(),
        _ => {
            let text = diff
                .get("diff")
                .and_then(serde_json::Value::as_str)
                .unwrap_or("");
            if text.trim().is_empty() {
                "#info:No diff available.".to_string()
            } else {
                text.to_string()
            }
        }
    }
}
