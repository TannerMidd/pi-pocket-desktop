use super::{DesktopState, insert_follow_up};
use crate::app_state::{DesignTab, SendingMessage};
use pp_protocol::types::DesignArtifactSummary;

#[test]
fn busy_composer_keeps_live_follow_up_for_one_retry() {
    let mut st = DesktopState::new_with_demo(None, None, true);
    st.apply_scene("chat");
    let id = st.app.active_session.unwrap();
    let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
    st.cmd_tx = Some(tx);
    st.app.demo_mode = false;
    st.app.connection = pp_state::ConnectionStatus::Connected {
        url: st.app.server_url.clone(),
    };
    st.app.user.role = "owner".into();
    st.app.user.sessions = None;
    st.design.tab = DesignTab::Canvas;
    st.design.selected_artifact = Some("landing".into());
    st.design.selected_version = Some(1);
    st.design.artifacts_by_room.insert(
        id,
        vec![DesignArtifactSummary {
            id: "landing".into(),
            title: "Landing".into(),
            group: None,
            kind: "page".into(),
            versions: Vec::new(),
        }],
    );
    st.start_design_live();
    let live = st.design.render.live.as_mut().unwrap();
    let serial = live.serial;
    live.follow_up = Some("Change the title".into());
    st.composer_edit.clear();
    st.composer_edit.insert("Draft");
    st.sending_messages.insert(
        "pending".into(),
        SendingMessage {
            conv_id: id,
            text: "Sending".into(),
            inline_quotes: Vec::new(),
            quotes: Vec::new(),
            attachments: Vec::new(),
            fingerprint: String::new(),
            from_pip: false,
            pip_quote: None,
        },
    );

    insert_follow_up(&mut st, serial);
    assert_eq!(st.composer_edit.text, "Draft");
    assert_eq!(
        st.design.render.live.as_ref().unwrap().follow_up.as_deref(),
        Some("Change the title")
    );

    st.sending_messages.clear();
    insert_follow_up(&mut st, serial);
    assert!(st.design.render.live.as_ref().unwrap().follow_up.is_none());
    insert_follow_up(&mut st, serial);
    assert_eq!(st.composer_edit.text, "Draft\n\nChange the title");
}
