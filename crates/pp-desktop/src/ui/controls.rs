//! Desktop adapters for shared controls whose Rune builders need local callbacks.

use rune::TextStyle;

/// Rune audits the editable line itself, not its taller field shell. Leave the
/// font size and shell padding alone, including in compact search bars.
pub(super) fn editor_style(style: TextStyle) -> TextStyle {
    style.lh(style.line_px().max(pp_design::a11y::MIN_HIT_TARGET))
}
