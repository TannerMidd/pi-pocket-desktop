use rune::{Cx, Env, Runtime, col};

use super::*;
use crate::theme_kit::build_kit_cached_for_state;
use crate::ui::markdown::reply_md;

fn files(src: &str) -> Vec<String> {
    image_files(src)
}

fn written(src: &str) -> String {
    let mut out = src.to_owned();
    for edit in edits(src).into_iter().rev() {
        out.replace_range(edit.range, &edit.replacement);
    }
    out
}

#[test]
fn finds_the_files_that_images_name() {
    assert_eq!(files("![a](/tmp/a.png) and ![b](pics/b.webp \"Title\")"), ["/tmp/a.png", "pics/b.webp"]);
    assert_eq!(files("![a](<my shots/a b.jpg>)"), ["my shots/a b.jpg"]);
    assert_eq!(files("![a](my shots/a b.jpg)"), ["my shots/a b.jpg"]);
    assert_eq!(files("![a](my%20shots/a%20b.jpg)"), ["my shots/a b.jpg"]);
    assert_eq!(files("![a](x/shot (1).png)"), ["x/shot (1).png"]);
    assert_eq!(files("![a [b]](x/a\\_b.png)"), ["x/a_b.png"]);
    assert_eq!(files("![a](file:///Users/me/a.png)"), ["/Users/me/a.png"]);
    assert_eq!(files("![a](file:///C:/a.png) ![b](C:\\shots\\b.png)"), ["C:/a.png", "C:\\shots\\b.png"]);
    assert_eq!(files("![a](~/a.png) ![π](/tmp/π.png)"), ["~/a.png", "/tmp/π.png"]);
    assert_eq!(files("![a](100%.png)"), ["100%.png"]);
}

#[test]
fn leaves_code_other_sites_and_unfinished_images_alone() {
    for src in [
        "`![a](/a.png)`",
        "``x ` ![a](/a.png)``",
        "```md\n![a](/a.png)\n```",
        "- x\n  ~~~\n  ![a](/a.png)\n  ~~~",
        "\\![a](/a.png)",
        "![a](https://example.com/a.png)",
        "![a](data:image/png;base64,AAAA)",
        "![a](//example.com/a.png)",
        "![a](/a.pn",
        "![a",
        "![a]",
        "![",
        "![a]()",
        "![a](<",
        "é`é ![",
    ] {
        assert!(files(src).is_empty(), "{src}: {:?}", files(src));
    }
    assert_eq!(files("```\ncode\n```\n![a](/a.png)"), ["/a.png"]);
}

#[test]
fn an_image_of_another_site_becomes_a_link_and_a_space_stays_in_the_name() {
    assert_eq!(written("![Plan](/a.png)"), "![Plan](/a.png)");
    assert_eq!(written("![Plan](/a b.png \"T\")"), "![Plan](</a b.png> \"T\")");
    assert_eq!(written("![Plan](https://e.com/a.png)"), "[Image: Plan](<https://e.com/a.png>)");
    assert_eq!(
        written("[![Build](https://e.com/a.svg)](https://e.com)"),
        "[Build](https://e.com)"
    );
}

const DOC: &str = "Two pictures.\n\n![First](/srv/first.png)\n\n![Tall](pics/tall one.png)\n\n![Lost](/srv/lost.png)\n\n![Later](/srv/later.png)\n\n![Site](https://example.com/x.png)";

fn view(s: &DesktopState, _: &mut Cx<DesktopState>) -> El {
    let k = build_kit_cached_for_state(s);
    col().w(600.0).child(reply_md(DOC, s, Some(101), &k).key("md").build(&k))
}

fn put(st: &mut DesktopState, path: &str, w: u32, h: u32) {
    let key = reply_image_key(101, path);
    let bytes =
        rune::image::encode_png_rgba8(w, h, &[90, 120, 200, 255].repeat((w * h) as usize)).unwrap();
    st.show_reply_image_for_test(&key, bytes);
}

#[test]
fn pictures_draw_in_the_text_and_open_large() {
    let mut st = DesktopState::new_with_demo(None, None, true);
    st.apply_scene("chat");
    put(&mut st, "/srv/first.png", 1200, 600);
    put(&mut st, "pics/tall one.png", 300, 1200);
    st.image_fetch_failed.insert(reply_image_key(101, "/srv/lost.png"));
    let mut rt = Runtime::new(st, view, (600.0, 1600.0), Env::new(true, 1.0));
    rt.frame(0.0);
    rt.frame(0.1);
    let all = rt.elements();
    let of = |label: &str| {
        all.iter()
            .find(|e| e.label.as_deref() == Some(label) || e.accessible_name.as_deref() == Some(label))
            .unwrap_or_else(|| panic!("no {label}"))
    };
    let first = of("Open image: First");
    assert!(first.focusable, "the keyboard reaches it");
    assert!((first.rect[2] - 600.0).abs() < 1.5 && (first.rect[3] - 300.0).abs() < 2.0, "{:?}", first.rect);
    let tall = of("Open image: Tall");
    assert!((tall.rect[3] - MAX_H).abs() < 2.0 && (tall.rect[2] - 115.0).abs() < 1.5, "{:?}", tall.rect);
    let texts: Vec<String> = all.iter().filter_map(|e| e.text.clone()).collect();
    assert!(texts.iter().any(|t| t == "Image not available: Lost"), "{texts:?}");
    assert!(texts.iter().any(|t| t == "Image: Later"), "{texts:?}");
    assert!(texts.iter().any(|t| t == "Image: Site"), "{texts:?}");

    let [x, y, w, h] = tall.rect;
    rt.pointer_move(x + w / 2.0, y + h / 2.0);
    rt.pointer_down(x + w / 2.0, y + h / 2.0);
    rt.pointer_up(x + w / 2.0, y + h / 2.0);
    rt.frame(0.2);
    assert_eq!(rt.state.overlay, Some(Overlay::ImageLightbox));
    assert_eq!(
        rt.state.lightbox_image_key.as_deref(),
        Some(reply_image_key(101, "pics/tall one.png").as_str())
    );
    assert_eq!(rt.state.lightbox_title, "Tall");
}

#[test]
fn a_picture_that_was_let_go_keeps_its_place_and_comes_back_into_view() {
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    let mut st = DesktopState::new_with_demo(Some(tx), None, true);
    st.apply_scene("chat");
    st.app.demo_mode = false;
    let _ = st.drain_events();
    let key = reply_image_key(101, "/srv/first.png");
    put(&mut st, "/srv/first.png", 1200, 600);
    for other in ["pics/tall one.png", "/srv/lost.png", "/srv/later.png"] {
        st.image_fetch_failed.insert(reply_image_key(101, other));
    }
    st.let_go_of_reply_image_for_test(&key);
    let scrolled = |s: &DesktopState, cx: &mut Cx<DesktopState>| {
        let above = if s.lightbox_title == "down" { 0.0 } else { 900.0 };
        col().child(rune::el().key("above").h(above)).child(view(s, cx))
    };
    let mut rt = Runtime::new(st, scrolled, (600.0, 700.0), Env::new(true, 1.0));
    let asked = |rx: &mut tokio::sync::mpsc::UnboundedReceiver<crate::worker::BackendCommand>| {
        let mut n = 0;
        while let Ok(cmd) = rx.try_recv() {
            n += usize::from(matches!(cmd, crate::worker::BackendCommand::FetchReplyImage { path, .. } if path == "/srv/first.png"));
        }
        n
    };
    rt.frame(0.0);
    rt.frame(0.1);
    assert_eq!(asked(&mut rx), 0, "it is not in view");
    rt.update(|s, _| s.lightbox_title = "down".into());
    for n in 2..6 {
        rt.frame(f64::from(n) * 0.1);
    }
    assert_eq!(asked(&mut rx), 1);
    let place = rt
        .elements()
        .into_iter()
        .find(|e| e.accessible_name.as_deref() == Some("Show image: First") || e.label.as_deref() == Some("Show image: First"))
        .expect("the place");
    assert!((place.rect[2] - 600.0).abs() < 1.5 && (place.rect[3] - 300.0).abs() < 2.0, "{:?}", place.rect);
}
