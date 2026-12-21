//! Stage-local input for the isolated Design renderer. Points are viewport CSS pixels.
use pp_protocol::types::DesignPoint;
use rune::{
    Cursor, Drag, El, Key, KeyEvent, KeyPlatform, Mods, Phase, PhysicalKeyCode, PointerButton,
    PointerEvent, SurfaceFit, SurfacePlace, Tx, WheelEvent,
};
use serde_json::{Value, json};

use crate::app_state::DesktopState;

#[derive(Clone, Copy)]
struct Stage {
    serial: u64,
    css: [f32; 2],
    inspect: bool,
}

impl Stage {
    fn point(self, size: [f32; 2], local: [f32; 2], scale: f32) -> Option<DesignPoint> {
        let [w, h] = self.css;
        let [x, y] = SurfaceFit::Fit.source_point_scaled(
            SurfacePlace::CENTRED,
            size,
            (w as u32, h as u32),
            local,
            scale,
        )?;
        // Rune includes the far edges. The session API does not.
        ((0.0..w).contains(&x) && (0.0..h).contains(&y)).then_some(DesignPoint { x, y })
    }

    fn drag(self, st: &mut DesktopState, d: &mut Drag, tx: &mut Tx, key: &str) {
        let point = self.point([d.w, d.h], [d.x, d.y], tx.scale());
        // Rune may replace the handler while the pointer is held. Keep the original
        // session in gesture scratch, in four exactly representable 16-bit pieces.
        let owner = [0, 16, 32, 48].map(|shift| f32::from((self.serial >> shift) as u16));
        let mode = if self.inspect { -1.0 } else { 1.0 };
        if d.phase == Phase::Down {
            let Some(p) = point else { return };
            tx.focus(key, false);
            d.data = mode;
            d.set_data_rect(owner);
            d.set_data_xy([p.x, p.y]);
        } else if d.data != mode || d.data_rect() != owner {
            return;
        }

        if self.inspect {
            if d.dx.hypot(d.dy) > 5.0 || d.cancelled() || point.is_none() {
                d.data = 0.0;
            } else if d.phase == Phase::Up
                && let Some(p) = point
            {
                st.design_live_pick(self.serial, p);
            }
            return;
        }

        let [x, y] = d.data_xy();
        let held = if d.phase == Phase::Down {
            d.press_mods()
        } else {
            tx.mods()
        };
        let mods = modifiers(held, tx.key_platform());
        if d.phase == Phase::Move {
            if let Some(p) = point
                && [p.x, p.y] != [x, y]
            {
                d.set_data_xy([p.x, p.y]);
                st.design_live_input(self.serial, movement(p, mods));
            }
            return;
        }

        // There is no remote cancel event. Balance every sent down, even if Rune
        // reports the initial press location on cancellation or Up is off-image.
        let p = point
            .filter(|_| !d.cancelled())
            .unwrap_or(DesignPoint { x, y });
        let button = match tx.button() {
            PointerButton::Primary => "left",
            PointerButton::Secondary => "right",
            PointerButton::Middle => "middle",
            _ => return,
        };
        let kind = if d.phase == Phase::Down { "down" } else { "up" };
        st.design_live_input(
            self.serial,
            json!({
                "kind": kind, "x": p.x, "y": p.y, "button": button,
                "clickCount": d.clicks.clamp(1, 3), "modifiers": mods,
            }),
        );
    }
}

pub(super) fn attach(
    mut stage: El,
    serial: u64,
    css: [f32; 2],
    inspect: bool,
    presenting: bool,
) -> El {
    if !css.into_iter().all(|v| v.is_finite() && v >= 1.0) {
        return stage;
    }
    let view = Stage {
        serial,
        css,
        inspect,
    };
    let key = match stage.key.as_deref() {
        Some(key) => key.to_owned(),
        None => {
            let key = format!("design-live-frame-{serial}");
            stage = stage.key(key.clone());
            key
        }
    };
    let drag_key = key.clone();
    let stage = stage
        .focusable(true)
        .hit()
        .cursor(if inspect {
            Cursor::Crosshair
        } else {
            Cursor::Pointer
        })
        .on_drag(move |st: &mut DesktopState, d: &mut Drag, tx: &mut Tx| {
            view.drag(st, d, tx, &drag_key);
        })
        .on_pointer_move_local(
            move |st: &mut DesktopState, ev: PointerEvent, tx: &mut Tx| {
                if ev.pressing {
                    return;
                }
                if let Some(p) = view.point([ev.w, ev.h], [ev.x, ev.y], tx.scale()) {
                    if inspect {
                        st.design_live_hover(serial, p);
                    } else {
                        st.design_live_input(
                            serial,
                            movement(p, modifiers(tx.mods(), tx.key_platform())),
                        );
                    }
                }
            },
        )
        .on_key(move |st: &mut DesktopState, ev: &KeyEvent, tx: &mut Tx| {
            if !tx.key_on_focused() {
                return false;
            }
            if inspect {
                if ev.key != Key::Enter || ev.mods != Mods::NONE {
                    return false;
                }
                st.design_live_pick(
                    serial,
                    DesignPoint {
                        x: css[0] / 2.0,
                        y: css[1] / 2.0,
                    },
                );
            } else if let Some(event) = key_event(ev, tx, presenting) {
                st.design_live_input(serial, event);
            } else {
                return false;
            }
            true
        });
    if inspect {
        return stage;
    }
    stage
        .pointer_buttons([PointerButton::Secondary, PointerButton::Middle])
        .on_wheel(move |_: &mut DesktopState, ev: WheelEvent, tx: &mut Tx| {
            let Some([dx, dy]) = wheel_delta(ev) else {
                return false;
            };
            let mods = modifiers(ev.mods, tx.key_platform());
            // WheelEvent carries local x/y but not the element's dimensions.
            tx.read_layout(&key, move |st: &mut DesktopState, rect, tx| {
                if let Some([_, _, w, h]) = rect
                    && let Some(p) = view.point([w, h], [ev.x, ev.y], tx.scale())
                {
                    st.design_live_input(
                        serial,
                        json!({
                            "kind": "wheel", "x": p.x, "y": p.y,
                            "deltaX": dx, "deltaY": dy, "modifiers": mods,
                        }),
                    );
                }
            });
            true
        })
}

fn movement(p: DesignPoint, mods: Value) -> Value {
    json!({ "kind": "move", "x": p.x, "y": p.y, "modifiers": mods })
}

fn wheel_delta(ev: WheelEvent) -> Option<[f32; 2]> {
    if ev.cancelled || !ev.dx.is_finite() || !ev.dy.is_finite() || (ev.dx == 0.0 && ev.dy == 0.0) {
        return None;
    }
    // Rune moves content; CDP moves the viewport.
    Some([ev.dx, ev.dy].map(|v| (-v).clamp(-5000.0, 5000.0)))
}

fn modifiers(m: Mods, platform: KeyPlatform) -> Value {
    let mac = platform == KeyPlatform::Mac;
    json!({
        "alt": m.alt, "shift": m.shift,
        "ctrl": m.ctrl || (!mac && m.cmd), "meta": m.logo || (mac && m.cmd),
    })
}

fn shell_shortcut(ev: &KeyEvent, tx: &Tx) -> bool {
    let platform = tx.key_platform();
    if matches!(ev.key, Key::Escape | Key::Tab | Key::Function(6))
        || (ev.key == Key::Function(10) && ev.mods.shift)
        || ev.edit_command_on(platform) == Some('v')
        || ev.is_window_menu_chord_on(platform)
    {
        return true;
    }
    let primary = crate::keys::mod_held(ev.mods, platform) || matches!(ev.key, Key::Command(_));
    let ch = match &ev.key {
        Key::Command(c) => Some(*c),
        Key::Text(s) if s.len() == 1 => Some(s.as_bytes()[0] as char),
        _ => None,
    };
    if primary && !ev.mods.alt {
        return ch.is_some_and(|c| {
            let c = if ('\x01'..='\x1a').contains(&c) {
                (c as u8 + b'a' - 1) as char
            } else {
                c
            };
            let extra = if platform == KeyPlatform::Mac {
                ev.mods.ctrl
            } else {
                ev.mods.logo
            };
            match c.to_ascii_lowercase() {
                'k' | 'b' | 'f' | 'm' | '/' | 'r' | 'n' => true,
                'v' => !extra && !ev.mods.shift,
                _ => false,
            }
        });
    }
    if !ev.mods.alt || primary {
        return !primary && ch == Some('?');
    }
    if matches!(ev.key, Key::Up | Key::Down) {
        return true;
    }
    // Option may type a symbol instead of the shortcut's letter (see keys::alt_chord_char).
    if let Some(c) = ch
        .filter(char::is_ascii_alphanumeric)
        .or_else(|| tx.key_base().filter(char::is_ascii_alphanumeric))
    {
        return matches!(
            c.to_ascii_lowercase(),
            '1'..='9' | 'n' | 'e' | 'p' | 'b' | 'a' | 't' | 'v'
        );
    }
    use PhysicalKeyCode as P;
    matches!(
        tx.physical_key(),
        Some(
            P::Digit1
                | P::Digit2
                | P::Digit3
                | P::Digit4
                | P::Digit5
                | P::Digit6
                | P::Digit7
                | P::Digit8
                | P::Digit9
                | P::KeyN
                | P::KeyE
                | P::KeyP
                | P::KeyB
                | P::KeyA
                | P::KeyT
                | P::KeyV
        )
    )
}

fn key_event(ev: &KeyEvent, tx: &Tx, presenting: bool) -> Option<Value> {
    if shell_shortcut(ev, tx)
        || (presenting
            && ev.mods == Mods::NONE
            && (matches!(ev.key, Key::Left | Key::Right | Key::Home | Key::End)
                || matches!(&ev.key, Key::Text(s) if s == " ")))
    {
        return None;
    }
    let mut mods = ev.mods;
    let name;
    let key = match &ev.key {
        Key::Text(s) => {
            let units = s.encode_utf16().take(1001).count();
            if !(1..=1000).contains(&units) || s.contains('\0') {
                return None;
            }
            let mac = tx.key_platform() == KeyPlatform::Mac;
            let option = mac && mods.alt && !mods.ctrl && !mods.cmd && !mods.logo;
            let alt_gr = tx.key_modifier_state().alt_graph()
                || (!mac && (mods.ctrl || mods.cmd) && mods.alt);
            if units > 1 || option || alt_gr {
                return Some(json!({ "kind": "insertText", "text": s }));
            }
            s.as_str()
        }
        Key::Command(c) if !c.is_control() => {
            mods.cmd = true;
            name = c.to_string();
            name.as_str()
        }
        Key::Enter => "Enter",
        Key::Backspace => "Backspace",
        Key::Delete => "Delete",
        Key::Insert => "Insert",
        Key::Left => "ArrowLeft",
        Key::Right => "ArrowRight",
        Key::Up => "ArrowUp",
        Key::Down => "ArrowDown",
        Key::Home => "Home",
        Key::End => "End",
        Key::PageUp => "PageUp",
        Key::PageDown => "PageDown",
        Key::Function(n @ 1..=12) => {
            name = format!("F{n}");
            name.as_str()
        }
        _ => return None,
    };
    Some(json!({ "kind": "keyPress", "key": key, "modifiers": modifiers(mods, tx.key_platform()) }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fit_excludes_letterbox_and_far_edges_at_device_scale() {
        let stage = Stage {
            serial: 1,
            css: [300.0, 100.0],
            inspect: false,
        };
        let map = |x, y| stage.point([100.0, 100.0], [x, y], 2.0);
        assert_eq!(map(50.0, 33.5), Some(DesignPoint { x: 150.0, y: 0.0 }));
        assert_eq!(map(50.0, 33.0), None);
        assert_eq!(map(50.0, 67.0), None);
        assert_eq!(map(100.0, 50.0), None);
        assert_eq!(map(f32::NAN, 50.0), None);
    }

    #[test]
    fn wheel_inverts_and_bounds_both_axes() {
        assert_eq!(
            wheel_delta(WheelEvent::new(-6000.0, 4.5)),
            Some([5000.0, -4.5])
        );
        assert_eq!(wheel_delta(WheelEvent::new(0.0, f32::INFINITY)), None);
        assert_eq!(wheel_delta(WheelEvent::new(0.0, 0.0)), None);
    }

    #[test]
    fn focused_keys_keep_local_navigation_and_bound_composed_text() {
        let tx = Tx::default();
        let key = |k: Key, presenting| key_event(&KeyEvent::from(k), &tx, presenting);
        for k in [Key::Escape, Key::Tab, Key::Command('k'), Key::Function(6)] {
            assert!(key(k, false).is_none());
        }
        for k in [
            Key::Left,
            Key::Right,
            Key::Home,
            Key::End,
            Key::Text(" ".into()),
        ] {
            assert!(key(k.clone(), true).is_none());
            assert_eq!(key(k, false).unwrap()["kind"], "keyPress");
        }
        assert_eq!(
            key(Key::Text("🦀".repeat(500)), false).unwrap()["kind"],
            "insertText"
        );
        assert!(key(Key::Text("🦀".repeat(501)), false).is_none());
        assert!(key(Key::Text("bad\0input".into()), false).is_none());
    }
}
