//! CPU structural goldens for desktop views, separate from the primitive gallery.
use std::fmt::Write;
use std::path::Path;

use pp_state::{Density, MotionPref, ThemeLook};
use rune::{Color, ElementInfo, Env, RendererKind, Runtime};

use super::{View, collect, view_state};

fn color(c: Color) -> String {
    format!(
        "#{:06x}{:02x}",
        pp_design::tokens::to_srgb_u32(c),
        (c.a * 255.0).round() as u8
    )
}

// Record rendered roles, geometry and colors, not dynamic content such as elapsed times.
fn landmark(elements: &[ElementInfo], key: &str, out: &mut String) {
    let mut matches = elements
        .iter()
        .filter(|e| !e.exiting && e.key.as_deref() == Some(key));
    let e = matches.next().unwrap_or_else(|| panic!("missing {key}"));
    assert!(matches.next().is_none(), "duplicate {key}");
    assert!(e.rect[2] > 0.0 && e.rect[3] > 0.0, "{key}: {:?}", e.rect);
    let [x, y, w, h] = e.rect.map(|v| (v * 2.0).round() * 0.5);
    // The native Mod K keycap takes space from the flexible edit, not the bar.
    // Check both the label and the exact width on each host. Keep one portable manifest.
    let width = if key == "launcher-edit" {
        let (ctrl_width, cmd_width) = (520.5, 547.0);
        let (label, expected) = if cfg!(target_os = "macos") {
            ("⌘K", cmd_width)
        } else {
            ("Ctrl K", ctrl_width)
        };
        assert!(
            elements.iter().any(|el| {
                !el.exiting
                    && el.text.as_deref() == Some(label)
                    && el.rect[0] >= x + w
                    && (y..y + h).contains(&el.rect[1])
            }),
            "missing {label} beside {key}"
        );
        assert_eq!(w, expected, "{key} with {label}");
        format!("[Ctrl:{ctrl_width},Cmd:{cmd_width}]")
    } else {
        w.to_string()
    };
    write!(
        out,
        " | {key} {} {x},{y} {width}x{h} r{} {}",
        e.role,
        e.radius,
        color(e.fill)
    )
    .unwrap();
    if let Some(c) = e.border_color {
        write!(out, " b{}", color(c)).unwrap();
    }
    if let Some(style) = &e.text_style {
        write!(
            out,
            " {}/{}/{}",
            style.size, style.line_height, style.weight
        )
        .unwrap();
    }
    if let Some(c) = e.text_color {
        write!(out, " t{}", color(c)).unwrap();
    }
}

#[test]
fn desktop_chrome_goldens() {
    let mut actual = String::new();
    let scenes: &[(View, &[&str])] = &[
        (
            View::Home,
            &[
                "home-top-menu",
                "home-act-new",
                "home-neofetch-pi",
                "home-swatch-accent",
            ],
        ),
        (
            View::Session,
            &[
                "sidebar-panel",
                "topbar-menu-101",
                "primary-scroll",
                "composer-column",
            ],
        ),
        (
            View::RunningBoard,
            &[
                "running-board-header",
                "running-board-icon",
                "running-board-heading",
            ],
        ),
        (View::InspectorFiles, &["inspector-header", "insp-close"]),
        (
            View::InspectorDesign,
            &["design-studio-header", "design-hdr-browser"],
        ),
        (View::InspectorPip, &["pip-composer", "pip-attach-btn"]),
        (
            View::Artifacts,
            &["artifacts-panel", "modal-close-All Artifacts"],
        ),
        (View::Launcher, &["launcher-panel", "launcher-edit"]),
        (View::Extensions, &["ext-modal-header", "ext-modal-close"]),
        (
            View::Appearance,
            &[
                "settings-workspace-panel",
                "settings-pane-title",
                "appearance-density",
                "appearance-density-tight",
            ],
        ),
    ];
    for &(view, keys) in scenes {
        for viewport in [(1440.0, 900.0), (800.0, 600.0)] {
            for (palette, look) in [
                ("pocket-dark", ThemeLook::Pocket),
                ("pocket-light", ThemeLook::Pocket),
                ("lantern", ThemeLook::Lantern),
            ] {
                let mut s = view_state(view);
                s.app.motion = MotionPref::Reduced;
                s.app.look = look;
                s.select_theme_id(palette);
                let mut rt = Runtime::new(s, crate::ui::render_root, viewport, Env::new(true, 1.0));
                rt.set_renderer_kind(RendererKind::Cpu);
                for font in crate::app_fonts() {
                    rt.add_static_font(font);
                }
                let (sans, mono) = pp_design::DEFAULT_FAMILIES;
                rt.set_font_families(sans, mono);
                for density in [Density::Comfortable, Density::Compact, Density::Tight] {
                    rt.update(|s, _| s.app.density = density);
                    for _ in 0..3 {
                        rt.frame(0.25);
                    }
                    let label = format!(
                        "{view:?}/{}x{}/{palette}/{density:?}",
                        viewport.0, viewport.1
                    );
                    let issues = collect(&rt);
                    assert!(issues.is_empty(), "{label}: {issues:?}");
                    actual.push_str(&label);
                    let elements = rt.elements();
                    for key in keys {
                        landmark(&elements, key, &mut actual);
                    }
                    actual.push('\n');
                }
            }
        }
    }
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/goldens/desktop.txt");
    if std::env::var("PP_DESKTOP_UPDATE_GOLDENS").as_deref() == Ok("1") {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, actual).unwrap();
        return;
    }
    let expected = std::fs::read_to_string(path).expect("checked-in desktop goldens");
    assert_eq!(actual.lines().count(), expected.lines().count());
    for (new, old) in actual.lines().zip(expected.lines()) {
        assert_eq!(new, old, "desktop chrome changed");
    }
}
