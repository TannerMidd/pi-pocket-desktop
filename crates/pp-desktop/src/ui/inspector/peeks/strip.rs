use super::*;

pub(crate) const HEIGHT: f32 = 108.0;

pub(crate) fn render_strip(s: &DesktopState, k: &Kit, t: &PocketTokens) -> El {
    let candidates = candidates(s);
    let mut controls = col()
        .key("peeks-strip-controls")
        .w(54.0)
        .gap(3.0)
        .items_center()
        .child(hide_button(k, t));
    for jump in jumps(s, &candidates, true, k, t) {
        controls = controls.child(jump);
    }
    let mut tiles = row()
        .key("peeks-scroll")
        .grow(1.0)
        .min_w(0.0)
        .shrink()
        .h_full()
        .items_center()
        .gap(6.0)
        .scroll_x();
    if candidates.is_empty() {
        tiles = tiles.child(
            text("Active, waiting and pinned sessions appear here.")
                .font(k.ty.small)
                .color(t.muted)
                .max_w(220.0)
                .wrap(),
        );
    }
    for sess in candidates {
        tiles = tiles.child(compact_card(s, sess, k, t));
    }
    row()
        .key("peeks-strip")
        .role("region")
        .label("Peeks")
        .w_full()
        .min_w(0.0)
        .h(HEIGHT)
        .min_h(HEIGHT)
        .padding(5.0)
        .gap(4.0)
        .items_center()
        .fill(t.panel)
        .border_sides([0.0, 0.0, 1.0, 0.0], t.hair)
        .child(tiles.pocket_scroll_bar(k))
        .child(controls)
}

/// Compact commands can be clipped. Open the original request rather than offering Allow.
fn compact_card(s: &DesktopState, sess: &SessionListItem, k: &Kit, t: &PocketTokens) -> El {
    let sid = sess.id;
    let peek = s.app.peeks.get(&sid);
    let (dot, status) = status(sess, t);
    let approval = pending(sess, peek);
    let target = approval
        .map(|a| a.conversation_id)
        .filter(|id| *id != 0)
        .unwrap_or(sid);
    let preview = approval
        .map(|a| approval_words(&a.tool, &a.subject))
        .or_else(|| {
            sess.step
                .as_ref()
                .map(|step| step.text.clone())
                .filter(|v| !v.is_empty())
        })
        .or_else(|| {
            let (from, line) = peek?.lines.last().and_then(peek_line_preview)?;
            Some(match from {
                Some(name) => format!("{name}: {line}"),
                None => line,
            })
        })
        .unwrap_or_else(|| sess.folder_basename().to_string());
    let head = col()
        .key(format!("peek-open-{sid}"))
        .w_full()
        .min_w(0.0)
        .gap(3.0)
        .px(5.0)
        .py(4.0)
        .radius(t.r_control)
        .hover_fill(t.card_raised)
        .cursor(Cursor::Pointer)
        .hit()
        .role("button")
        .focusable(true)
        .press_on_return()
        .label(format!(
            "Open {}: {status} — {preview}",
            sess.display_title()
        ))
        .on_press(move |st: &mut DesktopState| st.select_session(target))
        .child(
            row()
                .w_full()
                .gap(5.0)
                .items_center()
                .child(el().size(7.0, 7.0).radius(t.r_round).fill(dot))
                .child(
                    text(sess.display_title())
                        .font(k.ty.small_medium)
                        .color(t.text)
                        .grow(1.0)
                        .fluid()
                        .truncate(),
                )
                .child(text(status).font(k.ty.small).color(dot)),
        )
        .child(
            text(truncate_chars(&preview, 140))
                .font(k.ty.small)
                .color(t.body)
                .fluid()
                .truncate(),
        );
    let mut card = col()
        .key(format!("peek-card-{sid}"))
        .w(236.0)
        .min_w(236.0)
        .h(90.0)
        .padding(5.0)
        .gap(3.0)
        .radius(t.r_card)
        .fill(t.card)
        .border(1.0, if waiting(sess) { t.warn } else { t.hair })
        .clip_rounded(t.r_card)
        .child(head);
    if let Some(peek) = peek {
        let rows = peek_agent_rows(s, peek);
        if let Some(agent) = rows.first() {
            let cid = agent.conversation_id;
            let name = format!("{}: {}", agent.name, agent.doing);
            let mut agents = row()
                .key(format!("peek-agents-{sid}"))
                .w_full()
                .min_w(0.0)
                .gap(4.0)
                .child(
                    PeekTarget::Agent(sid, cid).watch(
                        row()
                            .key(format!("peek-agent-{sid}-{cid}"))
                            .grow(1.0)
                            .shrink()
                            .min_w(0.0)
                            .min_h(26.0)
                            .items_center()
                            .px(5.0)
                            .radius(t.r_control)
                            .fill(t.card_raised)
                            .hover_fill(t.well)
                            .hit()
                            .cursor(Cursor::Pointer)
                            .role("button")
                            .focusable(true)
                            .press_on_return()
                            .label(name.clone())
                            .on_press(move |st: &mut DesktopState| st.open_subagent(cid))
                            .child(
                                text(name)
                                    .font(k.ty.small)
                                    .color(if agent.waiting { t.warn } else { t.body })
                                    .fluid()
                                    .truncate(),
                            ),
                    ),
                );
            if let Some(next) = rows.get(1) {
                let first_more = next.conversation_id;
                agents = agents.child(
                    icon_small_button(
                        &icons::CHEVRON_RIGHT,
                        &format!("+{}", rows.len() - 1),
                        k,
                        t,
                        move |st: &mut DesktopState| {
                            st.subagents_board_selected = Some(first_more);
                            st.open_workspace_board(WorkspaceBoard::Subagents);
                        },
                    )
                    .key(format!("peek-agents-more-{sid}")),
                );
            }
            card = card.child(agents);
        }
    }
    PeekTarget::Tile(sid).watch(card)
}
