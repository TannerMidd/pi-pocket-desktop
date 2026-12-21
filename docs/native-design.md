# Native design inventory

These are source matches in `crates/pp-desktop/src/ui` at `9d0a8b5`, not counts of rendered elements. The same scan at `398d7a5` gives the baseline. It excludes test files, top-level test blocks and line comments. It is a text search, not a Rust parser.

| Area | Numeric radius | `TextStyle::new` | Literal color | Local shadow | Adapter call |
|---|---:|---:|---:|---:|---:|
| PiP | 0 | 0 | 0 | 0 | 14 |
| Artifacts | 0 | 0 | 0 | 0 | 12 |
| Design | 0 | 0 | 4 | 0 | 81 |
| Inspector | 0 | 3 | 0 | 0 | 50 |
| Launcher | 0 | 0 | 0 | 0 | 7 |
| Other sheets | 4 | 4 | 0 | 0 | 332 |
| Sidebar | 0 | 1 | 0 | 0 | 14 |
| Transcript | 6 | 1 | 0 | 1 | 25 |
| Other chrome and overlays | 64 | 60 | 1 | 1 | 227 |
| **Total** | **74** | **69** | **5** | **2** | **762** |
| At `398d7a5` | 188 | 211 | 21 | 14 | 766 |

Count numeric first arguments to `.radius`, direct `TextStyle::new`, literal RGB(A) and `color_u32` arguments, `Color::BLACK`/`WHITE`, `.shadow` and `Shadow {`. Do not count transparent fills. PiP, launcher and artifact paths take priority over parent directories. The 4 Design colors are the explicit light/dark canvas backdrops and their text colors. The other literal is the invite QR code’s white margin. Both local shadows draw status rings, not panel elevation.

The adapter count includes 278 `sheet_button` and `sheet_button_tx` calls, 91 sheet toggle calls, 183 badge helpers and 210 other action, section, segmented control, heading or empty-state helpers. These are calls, not independent implementations. Many already use `pp_design` for focus, spacing, typography, layout or the whole control. Rows with custom content, editor transactions, custom badge colors or a non-registry icon still need an adapter. Do not replace those with a nested focus target.

## Compatibility checks

- `ui/sidebar/own1_tests.rs` checks that “Working” still fits at 220 pt. Use `TypeScale::sidebar_status()` for measurement and rendering. Its 11.5 pt sans metrics preserve the state word where the 12 pt small role does not.
- `scroll_bar_style` now uses the shared thumb resolved for Rune’s active blend space, without a local color override. Keep the horizontal diff and file checks as well as the vertical list and shortcuts checks.
- Home, the session bar and the boards now use shared text roles. The large Home emblem and compact count marks retain their own metrics.
- Palette cards and layout controls stay mounted. Keep keyboard navigation, reorder actions, focus rings and scroll-to-key working after density changes.
- Keyed destructive actions use `DangerSoft` for the label, icon and all interaction states. The final Memory removal confirmation still uses the solid `Danger` variant.
- Narrow actions and choices use `truncate_label(true)`. Standard status and Design badges use the shared badge when its ink matches. Custom foregrounds keep their original color and show the complete label on hover when truncated.
- Sidebar count and age measurements use the same shared badge and keycap roles as the rendered text. The shared checkbox indicator keeps a 15 pt visual inside the 24 pt selection target.
- Quick and Compare pin the keyboard option in `VirtualList` above 32 entries. The row revision covers the ordered keys. A separate slot key preserves the press identity and accessible option key. Compare keeps group headings inline: Rune cannot make a header sticky across the slices on either side of a pin.
- See [performance measurements](performance.md) and [native parity](parity.md).
