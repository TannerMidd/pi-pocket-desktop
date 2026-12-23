use pp_protocol::types::{ClientBlock, ClientEntry};
use pp_protocol::ServerEvent;
use pp_state::ConnectionStatus;
use tokio::sync::mpsc::{UnboundedReceiver, unbounded_channel};

use super::*;
use crate::worker::BackendEvent;

fn state() -> (DesktopState, UnboundedReceiver<BackendCommand>) {
    let (tx, rx) = unbounded_channel();
    let mut st = DesktopState::new_with_demo(Some(tx), None, true);
    st.apply_scene("chat");
    st.app.demo_mode = false;
    connect(&mut st, "c1");
    st.update_reply_images();
    (st, rx)
}

fn connect(st: &mut DesktopState, id: &str) {
    st.app.connection = ConnectionStatus::Connected { url: "http://127.0.0.1:4001".into() };
    st.app.connection_id = Some(id.into());
}

/// As a server that stops: the old id stays.
fn lose(st: &mut DesktopState) {
    st.apply_backend_event(BackendEvent::Server(ServerEvent::Reconnecting {
        attempt: 1,
        reason: "restart".into(),
    }));
    assert!(st.app.connection_id.is_some());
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
    st.show_reply_image_for_test(&reply_image_key(conv, path), bytes);
}

fn request_of(st: &DesktopState, path: &str) -> u64 {
    st.reply_images.sent.borrow()[&reply_image_key(101, path)]
}

fn answer(st: &mut DesktopState, path: &str, request: u64, bytes: Option<Vec<u8>>) {
    let key = reply_image_key(101, path);
    st.apply_backend_event(BackendEvent::ReplyImageAnswer { key, request, bytes });
}

fn fail(st: &mut DesktopState, path: &str) {
    let request = request_of(st, path);
    answer(st, path, request, None);
}

fn finish_decoding(st: &mut DesktopState) {
    if let Some(decoding) = &st.reply_images.decoding {
        let _ = decoding.image.wait();
    }
    st.update_reply_images();
}

#[test]
fn a_late_answer_of_the_old_connection_does_not_take_the_place_of_the_new_request() {
    let (mut st, mut rx) = state();
    let path = "/srv/a.png";
    let key = reply_image_key(101, path);
    for late in [None, Some(png(4, 4))] {
        st.request_reply_image(101, path);
        let old = request_of(&st, path);
        lose(&mut st);
        connect(&mut st, &format!("after-{old}"));
        st.update_reply_images();
        st.request_reply_image(101, path);
        let new = request_of(&st, path);
        assert!(new > old);
        assert_eq!(asked(&mut rx), [path, path]);

        answer(&mut st, path, old, late);
        assert!(!st.image_fetch_failed.contains(&key), "the new request still runs");
        assert!(st.reply_images.decoding.is_none());
        answer(&mut st, path, new, Some(png(8, 8)));
        finish_decoding(&mut st);
        assert_eq!(st.decoded_images[&key].size(), Some([8, 8]), "the new answer shows");
        st.drop_reply_image(&key);
    }

    // The same for a change of the person: the numbers do not start again.
    st.request_reply_image(101, path);
    let old = request_of(&st, path);
    st.reset_reply_images();
    assert_eq!(st.reply_images.requests.get(), old);
}

#[test]
fn a_file_that_failed_while_the_server_restarts_is_asked_again_in_the_next_connection() {
    let (mut st, mut rx) = state();
    assert!(st.request_reply_image(101, "/srv/a.png"));
    assert!(st.request_reply_image(101, "/srv/a.png"));
    assert!(!st.request_reply_image(102, "/srv/other-session.png"));
    assert_eq!(asked(&mut rx), ["/srv/a.png"]);

    lose(&mut st);
    let key = reply_image_key(101, "/srv/a.png");
    fail(&mut st, "/srv/a.png");
    st.update_reply_images();
    assert!(st.image_fetch_failed.contains(&key));
    assert!(!st.request_reply_image(101, "/srv/b.png"));
    assert!(asked(&mut rx).is_empty(), "nothing is asked without the server");

    connect(&mut st, "c2");
    assert!(st.update_reply_images(), "the reply draws again");
    assert!(!st.image_fetch_failed.contains(&key));
    assert!(st.request_reply_image(101, "/srv/a.png"));
    assert_eq!(asked(&mut rx), ["/srv/a.png"]);
}

#[test]
fn a_connection_draws_again_only_for_a_reply_that_waits_for_an_image() {
    for waits in [false, true] {
        let (mut st, _rx) = state();
        lose(&mut st);
        st.update_reply_images();
        if waits {
            assert!(!st.request_reply_image(101, "/srv/a.png"));
        }
        connect(&mut st, "c2");
        assert_eq!(st.update_reply_images(), waits);
    }
}

#[test]
fn only_a_few_files_are_asked_or_decoded_at_the_same_time() {
    let (mut st, mut rx) = state();
    for n in 0..8 {
        assert!(st.request_reply_image(101, &format!("/srv/{n}.png")));
    }
    assert_eq!(asked(&mut rx).len(), AT_ONCE);
    for n in 0..AT_ONCE {
        let path = format!("/srv/{n}.png");
        let request = request_of(&st, &path);
        answer(&mut st, &path, request, Some(png(8, 8)));
    }
    assert!(asked(&mut rx).is_empty(), "files that wait for the decoder count too");
    assert_eq!(st.reply_images.arrived.len(), AT_ONCE - 1, "1 decodes");
    let _ = st.reply_images.decoding.as_ref().unwrap().image.wait();
    st.update_reply_images();
    assert_eq!(asked(&mut rx), ["/srv/3.png"]);
    fail(&mut st, "/srv/3.png");
    assert_eq!(asked(&mut rx), ["/srv/4.png"], "a failure makes room too");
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
    assert!(st.image_fetch_failed.contains(&key));
    assert!(st.reply_images.decoding.is_none());
}

#[test]
fn a_small_file_with_a_huge_picture_is_refused_from_its_header() {
    let (mut st, _rx) = state();
    // 1 pixel of data, but the header says 16,000 x 16,000 (0.7 GB with 3 bytes for each pixel).
    let mut bomb = png(1, 1);
    let ihdr = bomb.windows(4).position(|w| w == b"IHDR").unwrap();
    for at in [ihdr + 4, ihdr + 8] {
        bomb[at..at + 4].copy_from_slice(&16_000u32.to_be_bytes());
    }
    let crc = crc32(&bomb[ihdr..ihdr + 17]);
    bomb[ihdr + 17..ihdr + 21].copy_from_slice(&crc.to_be_bytes());
    let key = reply_image_key(101, "/srv/bomb.png");
    st.reply_images.sent.get_mut().insert(key.clone(), 0);
    answer(&mut st, "/srv/bomb.png", 0, Some(bomb));
    let err = st.reply_images.decoding.as_ref().unwrap().image.wait().unwrap_err();
    assert!(err.to_string().contains("pixel budget"), "{err}");
    st.update_reply_images();
    assert!(st.image_fetch_failed.contains(&key));

    let svg = br##"<svg xmlns="http://www.w3.org/2000/svg" width="90000" height="90000"><rect width="9" height="9"/></svg>"##;
    arrive(&mut st, 101, "/srv/huge.svg", svg.to_vec());
    let key = reply_image_key(101, "/srv/huge.svg");
    assert_eq!(st.decoded_images[&key].size(), Some([2048, 2048]));
    let rev = st.reply_images.rev;
    finish_svg(&mut st);
    assert_eq!(st.decoded_images[&key].size(), Some([2048, 2048]));
    assert_eq!(st.image_display_size(&key), Some([90_000, 90_000]));
    assert_ne!(st.reply_images.rev, rev, "the reply draws again");
}

fn crc32(bytes: &[u8]) -> u32 {
    !bytes.iter().fold(!0u32, |crc, b| {
        (0..8).fold(crc ^ u32::from(*b), |c, _| if c & 1 == 1 { 0xedb8_8320 ^ (c >> 1) } else { c >> 1 })
    })
}

fn finish_svg(st: &mut DesktopState) {
    for _ in 0..2000 {
        if !st.svg_rasters.draws(is_reply_image) && st.reply_images.decoding.is_none() {
            return;
        }
        st.finish_svg_rasters();
        st.update_reply_images();
        assert!(st.decoded_images.values().all(Image::is_ready), "the first drawing stays until then");
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    panic!("the SVG job did not end");
}

const SVG: &[u8] =
    br##"<svg xmlns="http://www.w3.org/2000/svg" width="20" height="10"><rect width="9" height="9"/></svg>"##;

#[test]
fn an_image_of_the_person_before_does_not_come_back() {
    let (mut st, _rx) = state();
    arrive(&mut st, 101, "/srv/a.svg", SVG.to_vec());
    let key = reply_image_key(101, "/srv/a.svg");
    assert!(st.svg_rasters.draws(is_reply_image), "a job still draws it");
    st.reply_images.sent.get_mut().insert(reply_image_key(101, "/srv/late.png"), 0);
    st.preview_svg("fence".into(), std::str::from_utf8(SVG).unwrap());

    st.forget_server_scope();
    assert!(!st.svg_rasters.draws(|_| true));
    assert_eq!(st.svg_rasters_drawn_count(), 0);
    assert!(st.image_display_size(&key).is_none());
    // The file that was on its way comes only now.
    answer(&mut st, "/srv/late.png", 0, Some(png(8, 8)));
    for _ in 0..40 {
        st.finish_svg_rasters();
        st.update_reply_images();
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert!(st.decoded_images.is_empty());
}

#[test]
fn an_svg_job_whose_image_was_let_go_does_not_put_it_back() {
    let (mut st, _rx) = state();
    st.preview_svg("fence".into(), std::str::from_utf8(SVG).unwrap());
    st.decoded_images.clear();
    for _ in 0..2000 {
        if !st.svg_rasters.draws(|_| true) {
            break;
        }
        st.finish_svg_rasters();
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert!(!st.svg_rasters.draws(|_| true));
    assert!(st.decoded_images.is_empty());
}

fn held(st: &DesktopState, conv: ConversationId) -> usize {
    st.decoded_images.keys().filter(|key| conv_of(key) == Some(conv)).count()
}

#[test]
fn older_sessions_let_go_of_their_images_first() {
    let (mut st, _rx) = state();
    // 2048 x 2048 pixels are 16 MiB.
    for n in 0..10 {
        arrive(&mut st, 102, &format!("/srv/old-{n}.png"), png(2048, 2040 + n));
    }
    for n in 0..8 {
        arrive(&mut st, 101, &format!("/srv/new-{n}.png"), png(2048, 2020 + n));
    }
    assert_eq!(held(&st, 101), 8);
    assert!(held(&st, 102) < 10);
    assert!(st.reply_image_bytes(|_| true) <= BUDGET);
}

#[test]
fn the_open_session_lets_go_of_what_is_not_on_screen_and_loads_it_again() {
    let (mut st, mut rx) = state();
    let key = |n: u32| reply_image_key(101, &format!("/srv/{n}.png"));
    arrive(&mut st, 101, "/srv/0.png", png(2048, 2000));
    st.reply_image_on_screen(&key(0), true);
    for n in 1..20 {
        arrive(&mut st, 101, &format!("/srv/{n}.png"), png(2048, 2000 + n));
        assert!(st.reply_image_bytes(|_| true) <= BUDGET);
    }
    assert!(st.decoded_images.contains_key(&key(0)), "it is on screen");
    assert!(st.decoded_images.contains_key(&key(19)));
    assert!(!st.decoded_images.contains_key(&key(1)));
    assert_eq!(st.reply_image_away(&key(1)), Some([2048, 2001]), "its place keeps its size");
    asked(&mut rx);

    assert!(st.reply_image_on_screen(&key(1), true), "it comes back into view");
    assert_eq!(asked(&mut rx), ["/srv/1.png"]);
    arrive(&mut st, 101, "/srv/1.png", png(2048, 2001));
    assert!(st.decoded_images.contains_key(&key(1)));
    assert!(st.reply_image_away(&key(1)).is_none());
}

#[test]
fn an_empty_place_on_screen_fills_after_the_connection_was_away() {
    let (mut st, mut rx) = state();
    for n in 0..3 {
        arrive(&mut st, 101, &format!("/srv/{n}.png"), png(8, 8));
        st.let_go_of_reply_image_for_test(&reply_image_key(101, &format!("/srv/{n}.png")));
    }
    let key = |n: u32| reply_image_key(101, &format!("/srv/{n}.png"));
    assert!(st.reply_image_on_screen(&key(0), true));
    st.reply_image_on_screen(&key(1), true);
    st.reply_images.away.get_mut(&key(1)).unwrap().crowded = true;
    asked(&mut rx);

    lose(&mut st);
    st.update_reply_images();
    connect(&mut st, "c2");
    st.update_reply_images();
    // 0 is on screen; 1 waits for a click; 2 is not on screen.
    assert_eq!(asked(&mut rx), ["/srv/0.png"]);
    let request = request_of(&st, "/srv/0.png");
    answer(&mut st, "/srv/0.png", request, Some(png(8, 8)));
    finish_decoding(&mut st);
    assert!(st.decoded_images.contains_key(&key(0)));
}

#[test]
fn images_on_screen_have_the_same_limit_and_do_not_push_each_other_out_for_ever() {
    let (mut st, mut rx) = state();
    let key = |n: u32| reply_image_key(101, &format!("/srv/{n}.png"));
    // The small size starts only when they use half of the budget.
    for n in 0..90 {
        st.reply_image_on_screen(&key(n), true);
        arrive(&mut st, 101, &format!("/srv/{n}.png"), png(2048, 2000 + n));
        assert!(st.reply_image_bytes(|_| true) <= BUDGET);
    }
    let gone = (0..90).find(|n| !st.decoded_images.contains_key(&key(*n))).expect("not all fit");
    asked(&mut rx);
    assert!(!st.reply_image_on_screen(&key(gone), true), "it waits for a click or a scroll");
    assert!(asked(&mut rx).is_empty());
    st.reply_image_on_screen(&key(gone), false);
    assert!(st.reply_image_on_screen(&key(gone), true));
    assert_eq!(asked(&mut rx).len(), 1);
}

fn reply_with(st: &mut DesktopState, text: &str) {
    let id = st.app.active_room().unwrap().order.last().unwrap() + 1;
    let room = st.app.rooms.get_mut(&101).unwrap();
    let entry = ClientEntry::Assistant {
        id,
        blocks: vec![ClientBlock::Text { text: text.into() }],
        stop_reason: None,
        error: None,
        model: None,
        provider: None,
        at: None,
        partial: None,
    };
    room.entries.insert(id, entry);
    room.order.push(id);
}

#[test]
fn a_new_reply_asks_again_for_a_file_that_is_shown() {
    let (mut st, mut rx) = state();
    arrive(&mut st, 101, "/srv/plan.png", png(8, 8));
    asked(&mut rx);
    reply_with(&mut st, "![Plan](/srv/plan.png) and ![the same](/srv/plan.png)");
    st.update_reply_images();
    assert_eq!(asked(&mut rx), ["/srv/plan.png"], "1 time for 1 reply");
    assert!(st.decoded_images.contains_key(&reply_image_key(101, "/srv/plan.png")));
    st.update_reply_images();
    assert!(asked(&mut rx).is_empty());

    // More replies while the file is on its way: 1 more time, after it came.
    for _ in 0..5 {
        reply_with(&mut st, "![Plan](/srv/plan.png)");
        st.update_reply_images();
    }
    assert!(asked(&mut rx).is_empty());
    arrive(&mut st, 101, "/srv/plan.png", png(9, 9));
    assert_eq!(asked(&mut rx), ["/srv/plan.png"]);
    arrive(&mut st, 101, "/srv/plan.png", png(9, 9));
    assert!(asked(&mut rx).is_empty());
}
