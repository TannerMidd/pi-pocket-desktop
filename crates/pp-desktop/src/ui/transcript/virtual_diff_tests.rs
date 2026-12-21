use crate::app_state::DesktopState;
use crate::theme_kit::{PocketTokens, build_kit_cached_for_state};
use rune::{Env, Key, KeyEvent, Mods, Runtime, ScrollSpec, col};

fn sample() -> Vec<String> {
    (0..160)
        .map(|i| match i {
            0 => "@@ -1,50 +1,100 @@".into(),
            25 => String::new(),
            72 => "+ café → 東京".into(),
            _ => format!("+ line {i}"),
        })
        .collect()
}

fn settle(rt: &mut Runtime<DesktopState>) {
    for _ in 0..12 {
        rt.frame(1.0 / 30.0);
    }
}

fn fixture() -> Runtime<DesktopState> {
    let mut rt = Runtime::new(
        DesktopState::new(None, None),
        |s, _| {
            let k = build_kit_cached_for_state(s);
            let mut lines = sample();
            if s.app.sessions_rev != 0 {
                lines[30].push_str(" changed");
            }
            col()
                .key("scroll")
                .w_full()
                .grow(1.0)
                .scroll(ScrollSpec { stick_bottom: true })
                .child(super::render_diff_well(
                    "patch".into(),
                    lines,
                    &k,
                    &k.ext::<PocketTokens>(),
                ))
        },
        (520.0, 300.0),
        Env::new(true, 1.0),
    );
    rt.update(|s, _| s.app.sessions_rev = 0);
    settle(&mut rt);
    rt
}

fn command(rt: &mut Runtime<DesktopState>, c: char) {
    rt.key(KeyEvent {
        key: Key::Command(c),
        mods: Mods {
            cmd: true,
            ..Mods::default()
        },
    });
    rt.frame(0.016);
}

#[test]
fn virtual_diff_copy_uses_unmounted_source_and_rejects_stale_ranges() {
    let mut rt = fixture();
    let board = rune::clipboard::memory();
    rt.use_clipboard(&board);
    rt.update(|_, tx| tx.scroll_center_in_instant("scroll", "patch-l-80"));
    settle(&mut rt);
    let rows = rt
        .elements()
        .into_iter()
        .filter_map(|e| e.key)
        .filter(|k| k.starts_with("patch-l-"))
        .collect::<Vec<_>>();
    assert!(
        rows.len() < 65 && rows.iter().any(|k| k == "patch-l-80"),
        "{rows:?}"
    );
    assert!(!rows.iter().any(|k| k == "patch-l-0" || k == "patch-l-159"));
    command(&mut rt, 'a');
    rt.update_if(|_, tx| {
        let range = tx.virtual_document_selection().expect("logical selection");
        assert_eq!(
            (range.start().row_index(), range.end().row_index()),
            (0, 159)
        );
        false
    });
    command(&mut rt, 'c');
    assert_eq!(board.text().unwrap().as_str(), sample().join("\n"));
    rt.update(|s, _| s.app.sessions_rev = 1);
    settle(&mut rt);
    rt.update_if(|_, tx| {
        assert!(tx.virtual_document_selection().is_none());
        false
    });
}
