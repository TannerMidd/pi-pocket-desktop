//! How text fits its box in Rune layouts.
//!
//! Rune's base style has `flex-shrink: 0`, and `el()` is a row. A wrapped `text` that is a
//! child of a row (or of an `el()`) keeps its one-line width: it runs past its parent, and a
//! clip cuts the end off. CSS gives a flex item `min-width: auto` and lets it shrink, so the
//! web app does not have this problem. These helpers put the CSS rule in one place.
//!
//! - A box that holds only text is a `col()`: its children stretch to its width.
//! - Text next to other items in a row uses [`TextFlow::flow`] (wraps) or `.truncate()`
//!   (one line with an ellipsis).
//! - A `col()` in a row that holds wrapped text uses [`TextFlow::fluid`].
//! - A pill or chip that shows server text uses [`TextFlow::fluid`], and its text uses
//!   `.truncate()`: `.truncate()` lets the text narrow, but the pill around it does not
//!   narrow by itself.

use rune::El;

pub trait TextFlow: Sized {
    /// Lets the element narrow inside a row (`flex-shrink: 1; min-width: 0`).
    fn fluid(self) -> Self;

    /// Text that wraps at the width of its parent: it breaks at spaces, breaks a long word
    /// only when the word alone does not fit (`overflow-wrap: anywhere`), and narrows inside
    /// a row.
    fn flow(self) -> Self;
}

impl TextFlow for El {
    fn fluid(self) -> Self {
        self.shrink().min_w(0.0)
    }

    fn flow(self) -> Self {
        self.wrap().wrap_anywhere().fluid()
    }
}

/// Layout checks for headless tests.
#[cfg(test)]
pub mod check {
    use rune::Runtime;
    use rune::runtime::ElementInfo;

    /// Tolerance for sub-point rounding in layout.
    const TOL: f32 = 1.0;

    /// One element that ends to the right of the content box of its parent.
    #[derive(Debug)]
    pub struct Overflow {
        pub path: String,
        pub key: Option<String>,
        pub text: Option<String>,
        pub over: f32,
        pub parent_key: Option<String>,
        /// Keys of the element and of all its ancestors, innermost first.
        pub keys: Vec<String>,
    }

    impl Overflow {
        /// Whether the element or one of its ancestors has a key that contains `part`.
        pub fn within(&self, part: &str) -> bool {
            self.keys.iter().any(|k| k.contains(part))
        }
    }

    impl std::fmt::Display for Overflow {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            let snippet: Option<String> = self.text.as_ref().map(|t| t.chars().take(48).collect());
            write!(
                f,
                "{:.1} pt past parent {:?}: key {:?} text {:?} at {}",
                self.over, self.parent_key, self.key, snippet, self.path
            )
        }
    }

    /// Keys of rune-kit widgets that place their own children on a canvas (a Mermaid diagram
    /// scales its nodes to fit): their children are not in flow.
    const CANVAS_KEYS: &[&str] = &["diagram"];

    fn skipped(all: &[ElementInfo], mut idx: Option<usize>) -> bool {
        while let Some(i) = idx {
            if all[i].scroll_axes[0]
                || all[i]
                    .key
                    .as_deref()
                    .is_some_and(|k| CANVAS_KEYS.contains(&k))
            {
                return true;
            }
            idx = all[i].parent;
        }
        false
    }

    fn keys(all: &[ElementInfo], mut idx: Option<usize>) -> Vec<String> {
        let mut out = Vec::new();
        while let Some(i) = idx {
            if let Some(k) = &all[i].key {
                out.push(k.clone());
            }
            idx = all[i].parent;
        }
        out
    }

    /// Lists every visible element that ends more than 1 pt to the right of the content box
    /// (rect minus padding and border) of its parent. Content in a box that scrolls sideways,
    /// and the canvas of a diagram, are not checked.
    pub fn horizontal_overflows<S: 'static>(rt: &Runtime<S>) -> Vec<Overflow> {
        let all = rt.elements();
        let mut out = Vec::new();
        for (idx, e) in all.iter().enumerate() {
            let Some(p_idx) = e.parent else { continue };
            if e.exiting || e.rect[2] <= 0.0 || e.rect[3] <= 0.0 || e.virtual_extent {
                continue;
            }
            if skipped(&all, Some(p_idx)) {
                continue;
            }
            let p = &all[p_idx];
            let content_right = p.rect[0] + p.rect[2] - p.inset[2];
            let right = e.rect[0] + e.rect[2];
            if right > content_right + TOL {
                out.push(Overflow {
                    path: e.path.clone(),
                    key: e.key.clone(),
                    text: e.text.clone(),
                    over: right - content_right,
                    parent_key: p.key.clone(),
                    keys: keys(&all, Some(idx)),
                });
            }
        }
        out
    }

    /// Fails with a list of every overflow (see [`horizontal_overflows`]) inside an element
    /// whose key contains `within` (all overflows when `within` is empty).
    pub fn assert_no_horizontal_overflow<S: 'static>(rt: &Runtime<S>, within: &str, label: &str) {
        let found: Vec<Overflow> = horizontal_overflows(rt)
            .into_iter()
            .filter(|o| within.is_empty() || o.within(within))
            .collect();
        if !found.is_empty() {
            let lines: Vec<String> = found.iter().map(ToString::to_string).collect();
            panic!(
                "{label}: {} element(s) run past their parent:\n{}",
                found.len(),
                lines.join("\n")
            );
        }
    }

    /// The rect of the element with `key`.
    pub fn rect_of<S: 'static>(rt: &Runtime<S>, key: &str) -> [f32; 4] {
        rt.elements()
            .into_iter()
            .find(|e| e.key.as_deref() == Some(key) && !e.exiting)
            .unwrap_or_else(|| panic!("no element with key `{key}`"))
            .rect
    }
}

#[cfg(test)]
mod tests {
    use super::TextFlow;
    use super::check::{horizontal_overflows, rect_of};
    use rune::{Cx, El, Env, Runtime, TextStyle, col, el, row, text};

    const LONG: &str = "A long line of tool output without a natural end: \
        /mnt/games/Development/pi-pocket-desktop-polish/crates/pp-desktop/src/ui/transcript.rs \
        and more words that must wrap inside the box and never run past its right edge.";

    struct S;

    fn font() -> TextStyle {
        TextStyle::new(13.0, 400.0)
    }

    fn view(_: &S, _: &mut Cx<S>) -> El {
        col()
            .key("root")
            .w(400.0)
            .child(
                el().key("raw-box").w_full().px(10.0).child(
                    text(LONG)
                        .key("raw-text")
                        .font(font())
                        .wrap()
                        .wrap_anywhere(),
                ),
            )
            .child(
                row()
                    .key("flow-box")
                    .w_full()
                    .px(10.0)
                    .gap(6.0)
                    .child(text("icon").key("flow-lead").font(font()))
                    .child(text(LONG).key("flow-text").font(font()).flow()),
            )
            .child(
                row().key("fluid-box").w_full().child(
                    col()
                        .key("fluid-col")
                        .fluid()
                        .child(text(LONG).key("fluid-text").font(font()).flow()),
                ),
            )
    }

    fn runtime() -> Runtime<S> {
        let mut rt = Runtime::new(S, view, (800.0, 800.0), Env::new(true, 1.0));
        rt.frame(0.0);
        rt
    }

    #[test]
    fn plain_wrapped_text_in_a_row_overflows_and_the_check_sees_it() {
        let rt = runtime();
        let found = horizontal_overflows(&rt);
        assert!(
            found.iter().any(|o| o.key.as_deref() == Some("raw-text")),
            "the check must report the Rune default: {found:?}"
        );
    }

    #[test]
    fn flow_text_wraps_inside_a_row_next_to_other_items() {
        let rt = runtime();
        let bx = rect_of(&rt, "flow-box");
        let tx = rect_of(&rt, "flow-text");
        assert!(
            tx[0] + tx[2] <= bx[0] + bx[2] - 10.0 + 0.5,
            "text {tx:?} box {bx:?}"
        );
        assert!(tx[3] > 30.0, "text must take more than one line: {tx:?}");
        let found = horizontal_overflows(&rt);
        assert!(
            found.iter().all(|o| o.key.as_deref() == Some("raw-text")),
            "only the plain case may overflow: {found:?}"
        );
    }

    #[test]
    fn fluid_column_lets_its_text_wrap() {
        let rt = runtime();
        let bx = rect_of(&rt, "fluid-box");
        let c = rect_of(&rt, "fluid-col");
        assert!(c[0] + c[2] <= bx[0] + bx[2] + 0.5, "col {c:?} box {bx:?}");
    }
}
