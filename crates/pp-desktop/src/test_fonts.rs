//! CIFIX-1: tests measure text with the app's bundled fonts, never with the machine's fonts.
//!
//! A test runtime (`Runtime::new`) starts with Rune's default families, `("Inter",
//! "ui-monospace")`, and `ui-monospace` is a system font: DejaVu Sans Mono on one Linux machine,
//! another font on the CI runner, Menlo or SF Mono on macOS. Text widths, and the layout tests
//! that read them, then changed from machine to machine (the first CI run of PR #1). Each
//! `DesktopState` of a test calls [`use_app_fonts`]: Rune loads no system font in the test
//! process, the app's fonts (`crate::app_fonts`) are registered, and the test thread uses the
//! app's families, as `build_app` gives them to the real app.

use std::cell::Cell;
use std::sync::Once;

/// Makes the text of this test thread use the app's bundled fonts and families only.
pub(crate) fn use_app_fonts() {
    static PROCESS: Once = Once::new();
    PROCESS.call_once(|| {
        rune::text::set_system_fonts(false);
        for font in crate::app_fonts() {
            rune::text::add_static_font(font);
        }
    });
    thread_local! {
        static CHOSEN: Cell<bool> = const { Cell::new(false) };
    }
    // Once per thread: a test that chooses other families later keeps its choice.
    if !CHOSEN.get() {
        let (sans, mono) = rune_theme_opencode::FAMILIES;
        rune::text::choose_families(sans, mono);
        CHOSEN.set(true);
    }
}
