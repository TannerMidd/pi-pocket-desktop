
use pp_protocol::types::ClientEntry;
use pp_state::{
    ActivityItem, ThinkingMode,
};


use super::super::tools::friendly_tool_label;

pub(super) fn format_activity_summary(
    items: &[ActivityItem<'_>],
    total_tools: usize,
    thinking_mode: ThinkingMode,
) -> String {
    let mut tool_names: Vec<String> = Vec::new();
    let mut thought_count = 0usize;

    for item in items {
        match item {
            ActivityItem::Thinking { .. } => {
                if thinking_mode != ThinkingMode::Off {
                    thought_count += 1;
                }
            }
            ActivityItem::Tool { name, args, .. } => {
                let label = friendly_tool_label(name, args);
                if !label.is_empty() && !tool_names.contains(&label) {
                    tool_names.push(label);
                }
            }
            ActivityItem::OrphanToolResult {
                entry: ClientEntry::ToolResult { name, .. },
            } => {
                if !name.is_empty() && !tool_names.iter().any(|n| n == name) {
                    tool_names.push(name.clone());
                }
            }
            ActivityItem::OrphanToolResult { .. } => {}
        }
    }

    let step_count = if total_tools > 0 {
        total_tools
    } else {
        thought_count.max(items.len())
    };
    let step_word = if step_count == 1 { "step" } else { "steps" };

    if !tool_names.is_empty() {
        let joined = if tool_names.len() > 4 {
            format!("{} +{}", tool_names[..4].join(", "), tool_names.len() - 4)
        } else {
            tool_names.join(", ")
        };
        format!("{step_count} {step_word} · {joined}")
    } else if thought_count > 0 {
        if thought_count == 1 {
            "1 thought".to_string()
        } else {
            format!("{thought_count} thoughts")
        }
    } else {
        format!("{step_count} {step_word}")
    }
}
