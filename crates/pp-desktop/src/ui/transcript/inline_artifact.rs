//! Native inline artifact cards for `artifact` tool calls published with `inline: true` (P-100).
//!
//! Matches Pi Pocket Web's `InlineRow` / `InlineArtifact` (`web/transcript-activity.js`,
//! `web/rich.js`): when an artifact call succeeds with `details.inline === true`, a string `id`,
//! and an integer `version`, render a card inline in the reply even when the surrounding activity
//! group is folded. Because the native desktop does not host an embedded HTML webview, the card
//! presents the artifact's title, version, kind badge, and **Open** (in-app viewer at that exact
//! version) / **Open in browser** controls, or a deleted notice when `room.artifacts_ended` marks
//! that version as gone.

use pp_protocol::types::{ClientEntry, ConversationId};
use pp_state::ActivityItem;
use rune::{Cursor, El, Tx, col, el, row, text};
use rune_kit::Kit;
use serde_json::Value;

use crate::app_state::DesktopState;
use crate::text_flow::TextFlow;
use crate::theme_kit::PocketTokens;
use crate::ui::icons;
use crate::ui::overlays_parity::{
    artifact_browser_url, normalize_artifact_kind, open_artifact_in_viewer,
};

/// Reference extracted from a completed `artifact` tool call published with `inline: true`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct InlineArtifactRef {
    pub(crate) call_id: String,
    pub(crate) id: String,
    pub(crate) title: String,
    pub(crate) version: u32,
}

/// Extracts an [`InlineArtifactRef`] from an [`ActivityItem`] using the web `InlineRow` rule
/// (`web/transcript-activity.js:1628-1633`): a completed non-error artifact tool result whose
/// `details` has `inline === true`, a non-empty string `id`, and an integer `version`.
pub(crate) fn published(item: &ActivityItem<'_>) -> Option<InlineArtifactRef> {
    let ActivityItem::Tool {
        entry_id,
        call_id,
        name,
        result: Some(ClientEntry::ToolResult {
            is_error: result_is_error,
            details: Some(details),
            ..
        }),
        is_error,
        ..
    } = item
    else {
        return None;
    };

    if !matches!(*name, "artifact" | "artifact_inline") || *is_error || *result_is_error {
        return None;
    }

    if details.get("inline").and_then(Value::as_bool) != Some(true) {
        return None;
    }

    let id = details
        .get("id")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())?;

    let version = details
        .get("version")
        .and_then(Value::as_u64)
        .and_then(|v| u32::try_from(v).ok())?;

    let title = details
        .get("title")
        .and_then(Value::as_str)
        .filter(|s| !s.trim().is_empty())
        .unwrap_or(id)
        .to_string();

    let key_call_id = if call_id.is_empty() {
        format!("entry-{entry_id}")
    } else {
        (*call_id).to_string()
    };

    Some(InlineArtifactRef {
        call_id: key_call_id,
        id: id.to_string(),
        title,
        version,
    })
}

/// Renders an inline artifact card keyed by `{pane_key}-iart-{call_id}`.
pub(crate) fn render_inline_artifact_card(
    s: &DesktopState,
    conv_id: ConversationId,
    art: &InlineArtifactRef,
    pane_key: &str,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let room = s.app.rooms.get(&conv_id);
    let deleted = room.is_some_and(|r| r.artifact_deleted(&art.id, art.version, &r.artifacts));
    let session_art = room.and_then(|r| r.artifacts.iter().find(|a| a.id == art.id));
    let raw_type = session_art
        .map(|a| a.r#type.as_str())
        .filter(|ty| !ty.trim().is_empty())
        .unwrap_or("html");
    let kind_label = normalize_artifact_kind(raw_type);
    let total_versions = session_art
        .map(|a| a.current.max(a.versions).max(art.version))
        .unwrap_or_else(|| art.version.max(1));

    let card_key = format!("{pane_key}-iart-{}", art.call_id);
    let heading = format!("{} · v{}", art.title, art.version);
    let border_color = if deleted { t.hair } else { t.hair_strong };
    let accent_strip = if deleted { t.hair_strong } else { t.brand };
    let (kind_fg, kind_bg) = if deleted {
        (t.muted, t.well)
    } else {
        match kind_label {
            "HTML" => (t.brand, t.brand_soft),
            "MARKDOWN" => (t.link, t.card_raised),
            "SVG" => (t.spark, t.card_raised),
            _ => (t.muted, t.card_raised),
        }
    };

    let header = row()
        .key(format!("{card_key}-hdr"))
        .w_full()
        .min_w(0.0)
        .px(14.0)
        .py(10.0)
        .gap(8.0)
        .items_start()
        .fill(t.card_raised.alpha(0.45))
        .border_sides([0.0, 0.0, 1.0, 0.0], t.hair)
        .child(
            el().key(format!("{card_key}-icon"))
                .pt(2.0)
                .child(icons::svg(
                    &icons::ARTIFACT,
                    14.0,
                    if deleted { t.muted } else { t.brand },
                )),
        )
        .child(
            text(&heading)
                .key(format!("{card_key}-title"))
                .font(k.ty.ui_medium)
                .color(if deleted { t.muted } else { t.text })
                .grow(1.0)
                .flow(),
        )
        .child(
            el().key(format!("{card_key}-kind"))
                .px(7.0)
                .py(2.0)
                .radius(t.r_pill)
                .fill(kind_bg)
                .child(text(kind_label).font(k.ty.small_medium).color(kind_fg)),
        );

    let body = if deleted {
        col()
            .key(format!("{card_key}-body"))
            .w_full()
            .min_w(0.0)
            .px(14.0)
            .py(12.0)
            .child(
                text("This artifact was deleted.")
                    .key(format!("{card_key}-deleted"))
                    .font(k.ty.small)
                    .color(t.muted)
                    .flow(),
            )
    } else {
        let open_id = art.id.clone();
        let open_title = art.title.clone();
        let open_type = raw_type.to_string();
        let open_version = art.version;
        let open_btn = row()
            .key(format!("{card_key}-open"))
            .role("button")
            .min_h(28.0)
            .px(11.0)
            .py(5.0)
            .gap(5.0)
            .items_center()
            .radius(t.r_control)
            .fill(t.brand_fill)
            .hover_fill(t.brand_fill_hover)
            .cursor(Cursor::Pointer)
            .hit()
            .on_press(move |st: &mut DesktopState| {
                open_artifact_in_viewer(
                    st,
                    conv_id,
                    open_id.clone(),
                    open_title.clone(),
                    open_type.clone(),
                    open_version,
                    total_versions,
                );
            })
            .child(icons::svg(&icons::EYE, 13.0, t.brand_fill_ink))
            .child(text("Open").font(k.ty.small_medium).color(t.brand_fill_ink));

        let browser_url = artifact_browser_url(&s.app.server_url, conv_id, &art.id, art.version);
        let browser_btn = row()
            .key(format!("{card_key}-browser"))
            .role("button")
            .min_h(28.0)
            .px(11.0)
            .py(5.0)
            .gap(5.0)
            .items_center()
            .radius(t.r_control)
            .fill(t.well)
            .border(1.0, t.hair_strong)
            .hover_fill(k.c.hover)
            .press_fill(k.c.pressed)
            .cursor(Cursor::Pointer)
            .hit()
            .on_press(move |st: &mut DesktopState, tx: &mut Tx| {
                if let Err(err) = tx.open_url(&browser_url) {
                    st.app
                        .push_notice("error", format!("Failed to open browser: {err:?}"));
                }
            })
            .child(icons::svg(&icons::EXTERNAL, 12.5, t.muted))
            .child(text("Open in browser").font(k.ty.small_medium).color(t.text));

        col()
            .key(format!("{card_key}-body"))
            .w_full()
            .min_w(0.0)
            .px(14.0)
            .py(12.0)
            .gap(10.0)
            .child(
                text(format!(
                    "Published {kind_label} artifact — open in the viewer or your browser."
                ))
                .key(format!("{card_key}-note"))
                .font(k.ty.small)
                .color(t.muted)
                .flow(),
            )
            .child(
                row()
                    .key(format!("{card_key}-actions"))
                    .w_full()
                    .min_w(0.0)
                    .gap(8.0)
                    .flex_wrap()
                    .items_center()
                    .child(open_btn)
                    .child(browser_btn),
            )
    };

    row()
        .key(&card_key)
        .role("group")
        .label(format!("Artifact: {heading}"))
        .w_full()
        .min_w(0.0)
        .items_stretch()
        .fill(t.card)
        .radius(12.0)
        .border(1.0, border_color)
        .clip_rounded(12.0)
        .child(
            el().key(format!("{card_key}-accent"))
                .w(3.0)
                .fill(accent_strip),
        )
        .child(
            col()
                .key(format!("{card_key}-inner"))
                .grow(1.0)
                .fluid()
                .child(header)
                .child(body),
        )
}

#[cfg(test)]
mod tests {
    use pp_protocol::types::ClientEntry;
    use pp_state::ActivityItem;
    use serde_json::{Value, json};

    use super::{InlineArtifactRef, published};
    use crate::ui::overlays_parity::artifact_browser_url;

    fn tool_result(is_error: bool, details: Option<Value>) -> ClientEntry {
        ClientEntry::ToolResult {
            id: 2,
            call_id: "call-1".into(),
            name: "artifact".into(),
            text: "Published".into(),
            is_error,
            at: None,
            details,
            clipped: None,
            images: None,
            partial: None,
        }
    }

    fn tool_item<'a>(
        name: &'a str,
        args: &'a Value,
        result: Option<&'a ClientEntry>,
        is_error: bool,
    ) -> ActivityItem<'a> {
        ActivityItem::Tool {
            entry_id: 1,
            call_id: "call-1",
            name,
            args,
            result,
            live_slot: None,
            is_error,
            is_running: false,
        }
    }

    #[test]
    fn b117a_published_accepts_inline_artifact_with_id_and_int_version() {
        let args = json!({ "inline": true });
        let res = tool_result(
            false,
            Some(json!({
                "inline": true,
                "id": "dash",
                "title": "Layout Metrics Dashboard",
                "version": 2,
            })),
        );
        let item = tool_item("artifact", &args, Some(&res), false);
        assert_eq!(
            published(&item),
            Some(InlineArtifactRef {
                call_id: "call-1".into(),
                id: "dash".into(),
                title: "Layout Metrics Dashboard".into(),
                version: 2,
            })
        );
    }

    #[test]
    fn b117a_published_defaults_title_to_id_and_accepts_legacy_artifact_inline() {
        let args = json!({});
        let res = tool_result(
            false,
            Some(json!({
                "inline": true,
                "id": "calc-widget",
                "version": 1,
            })),
        );
        let item = tool_item("artifact_inline", &args, Some(&res), false);
        assert_eq!(
            published(&item),
            Some(InlineArtifactRef {
                call_id: "call-1".into(),
                id: "calc-widget".into(),
                title: "calc-widget".into(),
                version: 1,
            })
        );
    }

    #[test]
    fn b117a_published_rejects_error_missing_id_non_inline_and_string_version() {
        let args = json!({});

        // Error result -> None
        let err_res = tool_result(
            true,
            Some(json!({ "inline": true, "id": "dash", "title": "Dash", "version": 1 })),
        );
        assert_eq!(
            published(&tool_item("artifact", &args, Some(&err_res), true)),
            None
        );
        assert_eq!(
            published(&tool_item("artifact", &args, Some(&err_res), false)),
            None
        );

        // Missing id -> None
        let no_id = tool_result(
            false,
            Some(json!({ "inline": true, "title": "Dash", "version": 1 })),
        );
        assert_eq!(
            published(&tool_item("artifact", &args, Some(&no_id), false)),
            None
        );

        // Empty id -> None
        let empty_id = tool_result(
            false,
            Some(json!({ "inline": true, "id": "", "title": "Dash", "version": 1 })),
        );
        assert_eq!(
            published(&tool_item("artifact", &args, Some(&empty_id), false)),
            None
        );

        // String version -> None
        let str_ver = tool_result(
            false,
            Some(json!({ "inline": true, "id": "dash", "title": "Dash", "version": "2" })),
        );
        assert_eq!(
            published(&tool_item("artifact", &args, Some(&str_ver), false)),
            None
        );

        // Float version -> None
        let float_ver = tool_result(
            false,
            Some(json!({ "inline": true, "id": "dash", "title": "Dash", "version": 1.5 })),
        );
        assert_eq!(
            published(&tool_item("artifact", &args, Some(&float_ver), false)),
            None
        );

        // inline: false or missing -> None
        let not_inline = tool_result(
            false,
            Some(json!({ "inline": false, "id": "dash", "title": "Dash", "version": 1 })),
        );
        assert_eq!(
            published(&tool_item("artifact", &args, Some(&not_inline), false)),
            None
        );

        // No result yet -> None
        assert_eq!(published(&tool_item("artifact", &args, None, false)), None);

        // Non-artifact tool -> None
        let valid_res = tool_result(
            false,
            Some(json!({ "inline": true, "id": "dash", "title": "Dash", "version": 1 })),
        );
        assert_eq!(
            published(&tool_item("bash", &args, Some(&valid_res), false)),
            None
        );
    }

    #[test]
    fn b117a_browser_url_matches_viewer_and_encodes_id() {
        assert_eq!(
            artifact_browser_url("http://127.0.0.1:8787/", 101, "layout-metrics", 2),
            "http://127.0.0.1:8787/a/101/layout-metrics/2"
        );
        assert_eq!(
            artifact_browser_url("http://127.0.0.1:8787", 101, "my chart/v1", 3),
            "http://127.0.0.1:8787/a/101/my%20chart%2Fv1/3"
        );
    }
}
