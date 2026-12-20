use pp_protocol::types::{ConversationId, DesignArtifactSummary};
use pp_state::format_bytes;
use rune::{Align, El, ScrollSpec, TextStyle, col, row, text};
use rune_kit::Kit;

use crate::app_state::{DesignTab, DesktopState};
use crate::text_flow::TextFlow;
use crate::theme_kit::{PocketScrollBar, PocketTokens};
use crate::ui::icons;
use crate::worker::BackendCommand;

use super::widgets::{format_timestamp_short, pill_badge, small_action_btn};

pub(super) fn render_versions_tab(
    conv_id: ConversationId,
    selected_art: Option<&DesignArtifactSummary>,
    active_version: Option<u32>,
    can_edit: bool,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let mut inner = col().w_full().min_w(0.0).padding(12.0).gap(8.0);

    let Some(art) = selected_art else {
        inner = inner.child(
            col()
                .w_full()
                .min_w(0.0)
                .px(16.0)
                .py(36.0)
                .center()
                .gap(6.0)
                .child(
                    text("No design selected")
                        .font(k.ty.ui_medium)
                        .color(t.text)
                        .w_full()
                        .align(Align::Center)
                        .flow(),
                )
                .child(
                    text(
                        "Create or select an HTML design artifact to inspect its version history.",
                    )
                    .font(k.ty.small)
                    .color(t.muted)
                    .w_full()
                    .align(Align::Center)
                    .flow(),
                ),
        );
        return col()
            .key("design-versions-empty-scroll")
            .w_full()
            .min_w(0.0)
            .grow(1.0)
            .min_h(0.0)
            .scroll(ScrollSpec::default())
            .child(inner)
            .pocket_scroll_bar(k);
    };

    let latest = art.latest_version();
    let mut versions = art.versions.clone();
    versions.sort_by_key(|a| std::cmp::Reverse(a.version));

    let mut top_row = row()
        .w_full()
        .min_w(0.0)
        .gap(8.0)
        .flex_wrap()
        .items_center()
        .justify_between()
        .child(
            text(format!(
                "Version timeline · {} ({} version{})",
                if art.title.is_empty() {
                    &art.id
                } else {
                    &art.title
                },
                art.versions.len(),
                if art.versions.len() == 1 { "" } else { "s" }
            ))
            .font(k.ty.small_medium)
            .color(t.muted)
            .flow(),
        );

    if versions.len() > 1 {
        let before_default = active_version
            .filter(|v| *v != latest)
            .unwrap_or_else(|| versions.get(1).map_or(1, |v| v.version));
        top_row = top_row.child(small_action_btn(
            "design-ver-compare-top",
            &icons::SPLIT,
            "Compare",
            false,
            k,
            t,
            move |st: &mut DesktopState| {
                st.open_design_compare(before_default, latest);
            },
        ));
    }

    inner = inner.child(top_row);

    for v in versions {
        let is_active = active_version == Some(v.version);
        let is_latest = v.version == latest;
        let art_id_prev = art.id.clone();
        let art_id_restore = art.id.clone();
        let ver_num = v.version;

        let mut meta_row = row()
            .w_full()
            .min_w(0.0)
            .gap(6.0)
            .items_center()
            .flex_wrap();
        meta_row = meta_row.child(
            text(format!("v{ver_num}"))
                .font(TextStyle::new(12.5, 680.0).mono().lh(16.0))
                .color(if is_active { t.brand } else { t.text }),
        );
        if is_latest {
            meta_row = meta_row.child(pill_badge(
                "Latest",
                t.ok,
                t.ok_soft,
                t.ok.alpha(0.38),
                k,
                t,
            ));
        }
        if let Some(from) = v.restored_from {
            meta_row = meta_row.child(pill_badge(
                format!("restored from v{from}"),
                t.link,
                t.well,
                t.link.alpha(0.38),
                k,
                t,
            ));
        }

        let mut sub_bits = Vec::new();
        if v.size > 0 {
            sub_bits.push(format_bytes(v.size as f64));
        }
        let ts = format_timestamp_short(v.created_at);
        if !ts.is_empty() {
            sub_bits.push(ts);
        }

        let mut actions =
            row()
                .min_w(0.0)
                .gap(6.0)
                .flex_wrap()
                .items_center()
                .child(small_action_btn(
                    format!("design-ver-preview-{ver_num}"),
                    &icons::EYE,
                    "Select",
                    is_active,
                    k,
                    t,
                    move |st: &mut DesktopState| {
                        st.design.tab = DesignTab::Canvas;
                        st.select_design_artifact(art_id_prev.clone(), Some(ver_num));
                    },
                ));

        if !is_latest {
            actions = actions.child(small_action_btn(
                format!("design-ver-compare-{ver_num}"),
                &icons::SPLIT,
                "Compare",
                false,
                k,
                t,
                move |st: &mut DesktopState| {
                    st.open_design_compare(ver_num, latest);
                },
            ));
        }
        if !is_latest && can_edit {
            actions = actions.child(
                small_action_btn(
                    format!("design-ver-restore-{ver_num}"),
                    &icons::HISTORY,
                    "Restore",
                    false,
                    k,
                    t,
                    move |st: &mut DesktopState| {
                        if !st.design_system_can_edit() || st.app.active_session != Some(conv_id) {
                            return;
                        }
                        st.send_command(BackendCommand::RestoreDesignVersion {
                            conv_id,
                            artifact_id: art_id_restore.clone(),
                            version: ver_num,
                        });
                    },
                )
                .help("Restore as a new version"),
            );
        }

        inner = inner.child(
            row()
                .key(format!("design-ver-row-{ver_num}"))
                .w_full()
                .min_w(0.0)
                .padding(10.0)
                .gap(8.0)
                .flex_wrap()
                .items_center()
                .justify_between()
                .radius(t.r_card)
                .fill(if is_active { t.brand_soft } else { t.card })
                .border(
                    1.0,
                    if is_active {
                        t.brand.alpha(0.45)
                    } else {
                        t.hair
                    },
                )
                .child(
                    col().grow(1.0).fluid().gap(3.0).child(meta_row).child(
                        text(sub_bits.join(" · "))
                            .font(k.ty.small)
                            .color(t.muted)
                            .w_full()
                            .flow(),
                    ),
                )
                .child(actions),
        );
    }

    col()
        .key("design-versions-scroll")
        .w_full()
        .min_w(0.0)
        .grow(1.0)
        .min_h(0.0)
        .scroll(ScrollSpec::default())
        .child(inner)
        .pocket_scroll_bar(k)
}
