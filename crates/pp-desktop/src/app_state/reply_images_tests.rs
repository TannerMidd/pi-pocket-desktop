use pp_protocol::types::{ClientBlock, ClientEntry};
use tokio::sync::mpsc::{UnboundedReceiver, unbounded_channel};

use super::*;
use crate::worker::BackendEvent;

fn state() -> (DesktopState, UnboundedReceiver<BackendCommand>) {
    let (tx, rx) = unbounded_channel();
    let mut st = DesktopState::new_with_demo(Some(tx), None, true);
    st.apply_scene("chat");
    st.app.demo_mode = false;
    st.app.connection_id = Some("c1".into());
    st.update_reply_images();
    (st, rx)
}

fn asked(rx: &mut UnboundedReceiver<BackendCommand>) -> Vec<String> {
    let mut paths = Vec::new();
    while let Ok(cmd) = rx.try_recv() {
        if let BackendCommand::FetchReplyImage { path, .. } = cmd {
            paths.push(path);
        }
    }
    paths
}

fn png(w: u32, h: u32) -> Vec<u8> {
    rune::image::encode_png_rgba8(w, h, &[90, 120, 200, 255].repeat((w * h) as usize)).unwrap()
}

fn arrive(st: &mut DesktopState, conv: ConversationId, path: &str, bytes: Vec<u8>) {
    let key = reply_image_key(conv, path);
    st.apply_backend_event(BackendEvent::ImageBytesReady { key: key.clone(), bytes });
    let _ = st.decoded_images[&key].wait();
    st.update_reply_images();
}

#[test]
fn a_file_is_asked_one_time_and_again_after_the_connection_was_away() {
    let (mut st, mut rx) = state();
    assert!(st.request_reply_image(101, "/srv/a.png"));
    assert!(st.request_reply_image(101, "/srv/a.png"));
    assert!(!st.request_reply_image(102, "/srv/other-session.png"));
    assert_eq!(asked(&mut rx), ["/srv/a.png"]);

    let key = reply_image_key(101, "/srv/a.png");
    st.apply_backend_event(BackendEvent::ImageFetchFailed { key: key.clone() });
    assert!(st.image_fetch_failed.contains(&key));

    st.app.connection_id = None;
    st.update_reply_images();
    assert!(!st.request_reply_image(101, "/srv/b.png"));
    assert!(asked(&mut rx).is_empty(), "nothing is asked without the server");

    st.app.connection_id = Some("c2".into());
    assert!(st.update_reply_images());
    assert!(!st.image_fetch_failed.contains(&key));
    st.request_reply_image(101, "/srv/a.png");
    assert_eq!(asked(&mut rx), ["/srv/a.png"]);
}

#[test]
fn a_connection_draws_again_only_for_a_reply_that_waits_for_an_image() {
    for waits in [false, true] {
        let (mut st, _rx) = state();
        st.app.connection_id = None;
        st.update_reply_images();
        if waits {
            assert!(!st.request_reply_image(101, "/srv/a.png"));
        }
        st.app.connection_id = Some("c2".into());
        assert_eq!(st.update_reply_images(), waits);
    }
}

#[test]
fn a_large_image_is_kept_small_and_tells_its_own_size() {
    let (mut st, _rx) = state();
    let rev = st.reply_images.rev;
    arrive(&mut st, 101, "/srv/big.png", png(5000, 2500));
    let key = reply_image_key(101, "/srv/big.png");
    assert_eq!(st.decoded_images[&key].size(), Some([2048, 1024]));
    assert_eq!(st.image_display_size(&key), Some([5000, 2500]));
    assert_ne!(st.reply_images.rev, rev, "the reply draws again");
}

#[test]
fn a_file_that_is_no_image_ends_as_not_available() {
    let (mut st, _rx) = state();
    arrive(&mut st, 101, "/srv/text.png", b"not an image".to_vec());
    let key = reply_image_key(101, "/srv/text.png");
    assert!(st.decoded_images[&key].error().is_some());
    assert!(st.reply_images.pending.is_empty());
}

#[test]
fn older_sessions_let_go_of_their_images_first() {
    let (mut st, _rx) = state();
    // 2048 x 2048 pixels are 16 MiB.
    for n in 0..10 {
        arrive(&mut st, 102, &format!("/srv/old-{n}.png"), png(2048, 2040 + n));
    }
    for n in 0..10 {
        arrive(&mut st, 101, &format!("/srv/new-{n}.png"), png(2048, 2020 + n));
    }
    let held = |conv| {
        st.decoded_images
            .keys()
            .filter(|key| conv_of(key) == Some(conv))
            .count()
    };
    assert_eq!(held(101), 10);
    assert!(held(102) < 10);
    assert!(st.reply_image_bytes(|_| true) <= BUDGET);
}

#[test]
fn a_new_reply_asks_again_for_a_file_that_is_shown() {
    let (mut st, mut rx) = state();
    arrive(&mut st, 101, "/srv/plan.png", png(8, 8));
    asked(&mut rx);
    let id = st.app.active_room().unwrap().order.last().unwrap() + 1;
    let room = st.app.rooms.get_mut(&101).unwrap();
    let entry = ClientEntry::Assistant {
        id,
        blocks: vec![ClientBlock::Text { text: "![Plan](/srv/plan.png)".into() }],
        stop_reason: None,
        error: None,
        model: None,
        provider: None,
        at: None,
        partial: None,
    };
    room.entries.insert(id, entry);
    room.order.push(id);
    st.update_reply_images();
    assert_eq!(asked(&mut rx), ["/srv/plan.png"]);
    assert!(st.decoded_images.contains_key(&reply_image_key(101, "/srv/plan.png")));
    st.update_reply_images();
    assert!(asked(&mut rx).is_empty());
}
