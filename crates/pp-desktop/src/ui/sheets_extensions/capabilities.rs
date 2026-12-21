use pp_protocol::types::ExtensionModuleRow;
use rune::{Color, El, col, el, row, text};
use rune_kit::Kit;

use crate::text_flow::TextFlow;
use crate::theme_kit::PocketTokens;
use crate::ui::icons;

use super::widgets::wrapped_text;

// ---------------------------------------------------------------------------
// Extension Capabilities Summary Card
// ---------------------------------------------------------------------------

pub(super) fn render_capabilities_card(m: &ExtensionModuleRow, k: &Kit, t: &PocketTokens) -> El {
    let mut tools: Vec<String> = Vec::new();
    let mut hooks: Vec<String> = Vec::new();
    let mut sections: Vec<String> = Vec::new();
    let mut wraps: Vec<String> = Vec::new();

    for info in &m.extensions {
        for tool in &info.tools {
            if !tools.contains(tool) {
                tools.push(tool.clone());
            }
        }
        for ro_tool in &info.read_only_tools {
            if !tools.contains(ro_tool) {
                tools.push(ro_tool.clone());
            }
        }
        for hook in &info.hooks {
            if !hooks.contains(hook) {
                hooks.push(hook.clone());
            }
        }
        for sec in &info.sections {
            if !sections.contains(sec) {
                sections.push(sec.clone());
            }
        }
        for w in &info.wraps {
            if !wraps.contains(w) {
                wraps.push(w.clone());
            }
        }
    }

    let commands: Vec<String> = m
        .web
        .as_ref()
        .map(|w| w.commands.clone())
        .unwrap_or_default();
    let routes: Vec<String> = m
        .web
        .as_ref()
        .map(|w| w.routes.clone())
        .unwrap_or_default();
    let client_ui = m.web.as_ref().and_then(|w| w.client.as_deref());

    let mut card = col()
        .key(format!("ext-caps-{}", m.file))
        .w_full()
        .min_w(0.0)
        .padding(18.0)
        .gap(12.0)
        .radius(t.r_card)
        .fill(t.card)
        .border(1.0, t.hair_strong)
        .child(
            row()
                .gap(7.0)
                .items_center()
                .child(
                    el().size(22.0, 22.0)
                        .center()
                        .radius(t.r_control)
                        .fill(t.brand_soft)
                        .child(icons::svg(&icons::LAYERS, 13.5, t.brand)),
                )
                .child(text("Capabilities").font(k.ty.ui_medium).color(t.text)),
        );

    let mut any_cap = false;

    if !tools.is_empty() {
        any_cap = true;
        card = card.child(render_cap_group("Tools", &tools, t.link, k, t));
    }
    if !hooks.is_empty() {
        any_cap = true;
        card = card.child(render_cap_group("Hooks", &hooks, t.spark, k, t));
    }
    if !commands.is_empty() {
        any_cap = true;
        let slash_cmds: Vec<String> = commands
            .iter()
            .map(|c| {
                if c.starts_with('/') {
                    c.clone()
                } else {
                    format!("/{c}")
                }
            })
            .collect();
        card = card.child(render_cap_group("Slash commands", &slash_cmds, t.brand, k, t));
    }
    if !routes.is_empty() {
        any_cap = true;
        card = card.child(render_cap_group("HTTP routes", &routes, t.muted, k, t));
    }
    if !sections.is_empty() {
        any_cap = true;
        card = card.child(render_cap_group("Prompt sections", &sections, t.muted, k, t));
    }
    if !wraps.is_empty() {
        any_cap = true;
        card = card.child(render_cap_group("Wraps", &wraps, t.muted, k, t));
    }

    if let Some(client_mod) = client_ui {
        any_cap = true;
        card = card.child(
            col()
                .w_full()
                .min_w(0.0)
                .padding(9.0)
                .gap(4.0)
                .radius(t.r_row)
                .fill(t.well)
                .border(1.0, t.link.alpha(0.35))
                .child(
                    row()
                        .gap(6.0)
                        .items_center()
                        .child(icons::svg(&icons::GLOBE, 13.5, t.link))
                        .child(
                            text("Custom browser UI")
                                .font(k.ty.small_medium)
                                .color(t.link),
                        ),
                )
                .child(wrapped_text(
                    format!(
                        "Ships a web client module ({client_mod}). Open Pi Pocket in a browser to use its custom panel."
                    ),
                    k.ty.small,
                    t.muted,
                )),
        );
    }

    if !any_cap {
        card = card.child(wrapped_text(
            if m.enabled {
                "No tools, hooks, commands, or routes registered."
            } else {
                "Enable this extension to register its tools, hooks, and routes."
            },
            k.ty.small,
            t.muted,
        ));
    }

    card
}

fn render_cap_group(
    heading: &str,
    items: &[String],
    pill_fg: Color,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let mut chips = row().w_full().gap(5.0).flex_wrap().items_center();
    for item in items {
        chips = chips.child(
            el().px(7.0)
                .py(2.0)
                .radius(t.r_row)
                .fill(t.well)
                .border(1.0, t.hair)
                .fluid()
                .child(text(item).font(k.ty.mono).color(pill_fg).truncate()),
        );
    }

    col()
        .w_full()
        .gap(5.0)
        .child(
            text(format!("{heading} ({})", items.len()))
                .font(k.ty.small_medium)
                .color(t.muted),
        )
        .child(chips)
}

