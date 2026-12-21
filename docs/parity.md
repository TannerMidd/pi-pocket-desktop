# Feature parity with the Pi Pocket web app

**97 %** for [Desktop `v0.1.0-alpha.9`](https://github.com/TannerMidd/pi-pocket-desktop/tree/b835e26) (`b835e26`) against [Pi Pocket `0.36.7`](https://github.com/TannerMidd/pi-pocket/tree/0505ffc9) (`0505ffc9`). This source comparison gives **465 points out of 478** (97.28 % before rounding down). It is not a live test of every feature or platform.

## Changes since the measured release

- **Session actions:** **Open in browser** opens the selected row’s session without changing the active desktop session or draft. The system browser chooses a tab or a window and can ask for sign-in. This is not a second native tab.
- **P-149:** Assistant now offers **Play reply** when audio output fails. It retries the queued answer, not the acknowledgement. Headless tests cover replay, cancellation, voice availability and keyboard activation. They do not test a physical audio device.
- **P-166:** Pocket Models now shows Lancet Guard status. Owners can set it up, manage the extension and confirm turning it off. Tests cover permissions, setup states, confirmation and an 800 × 600 layout.
- **PiP:** The floating panel accepts file drops and clipboard files or images. Its feed uses the transcript’s image display, retry and lightbox controls. Model search checks name, ID and provider and puts favorites first. Choosing a model changes PiP only.
- **Design system:** Viewers can read the full guidelines, component token references, notes and suggested fixes. The inspector keeps long token lists reachable and retains mode-specific editor drafts. Component states are text labels, not live HTML previews.
- **Design Compare:** Zoom and Fit now work on both saved previews. Each version scrolls independently. Swapping versions keeps the zoom. Compare still uses PNGs and does not create an export.
- **Design review:** Comment drafts and unqueued text changes stay with their session, artifact and version. **Edit target text** opens the text editor when a saved comment on the current version includes a selector and the original text. It keeps the supplied data-pid with the unchanged selector. This does not enable element picking on a PNG or live page editing.
- **Design Check:** Open and accepted findings show the full selector, data-pid, current value and suggestion when provided. These fields wrap and can be selected. The native view does not place pins on the preview: a check finding has no element rectangle, and a static PNG cannot resolve a selector.
- **Appearance:** The transcript and composer use the web column measures. Structural tests check Pocket dark, Pocket light and Lantern at all three densities, at 1440 × 900 and 800 × 600. See [desktop performance checks](performance.md) for coverage and timing limits.

The scores and remaining gaps below describe the pinned alpha.9 release, not this branch.

## By area

| Area | Measured | Full | Partial | Missing | Parity |
|---|---:|---:|---:|---:|---:|
| Models and providers | 27 | 27 | 0 | 0 | 100 % |
| App shell, launcher, shortcuts | 39 | 39 | 0 | 0 | 100 % |
| Inspector panels | 31 | 30 | 1 | 0 | 98 % |
| Composer | 40 | 39 | 1 | 0 | 98 % |
| Transcript and approvals | 129 | 126 | 3 | 0 | 98 % |
| Settings, account, people | 46 | 44 | 2 | 0 | 97 % |
| Linked sessions and agents | 49 | 47 | 2 | 0 | 97 % |
| Sessions and sidebar | 64 | 61 | 1 | 2 | 96 % |
| Looks and themes | 10 | 9 | 1 | 0 | 95 % |
| Extensions | 22 | 20 | 1 | 1 | 93 % |
| Voice | 6 | 5 | 1 | 0 | 91 % |
| Design canvas | 15 | 8 | 7 | 0 | 76 % |
| **Total** | **478** | **455** | **20** | **3** | **97 %** |

## What still needs the web app

The **3 missing features** are opening a session in a new tab, third-party extension actions on individual session rows, and the general interface for running third-party JavaScript extension modules. Desktop can open the web app, but that does not run the module in Desktop.

The **20 partial features** are grouped below. Each item counts once, even when it has several limitations.

| Area | Partial | What works and what is missing |
|---|---:|---|
| Inspector panels | 1 | Files previews Markdown, but not HTML. |
| Composer | 1 | Button order, visibility and overflow work. Third-party JavaScript buttons do not. |
| Transcript and approvals | 3 | Inline artifact cards lack interaction and saved state. SVG fences have a preview, but HTML fences cannot run. Standard cards work, but third-party surface components need the web app. |
| Settings, account, people | 2 | Pocket Models includes Hush, Pippen and Pulse Nano. Lancet Guard setup is in Extensions, not in Pocket Models. The app menu lacks third-party JavaScript actions. |
| Linked sessions and agents | 2 | PiP drafts, quotes and attachments follow placement changes, but floating PiP lacks the web app’s full drop, paste and image display support. PiP model and thinking changes are isolated from session defaults, but the floating picker lacks search and favorites. |
| Sessions and sidebar | 1 | The selection bar has built-in actions such as Tags and Clean up, not arbitrary extension actions. |
| Looks and themes | 1 | Font controls work, but the pinned Rune text engine disables code ligatures in monospace text. |
| Extensions | 1 | The inspector can open built-in tools such as Classifier Hub, not every module’s custom screen. |
| Voice | 1 | Pippen reads answers aloud and Stop interrupts playback. Desktop lacks the web app’s [Play reply](https://github.com/TannerMidd/pi-pocket/blob/0505ffc9/web/assistant-mode.js#L492-L502) action to replay a completed answer. |
| Design canvas | 7 | Preview and Compare use static images from explicit PNG exports. Present opens a browser. Comments lack element picking, and text edits lack click-to-edit on the page. Checks lack rendered finding pins. The design system limits long token lists and does not render component states. |

Opening Design, changing a viewport, selecting a version or slide, and comparing versions do not write files. **Export** writes to the session folder and can replace files. **Save locally** downloads the result. Check reports follow the session, version, mode and size. Custom and rotated sizes use the nearest server preset, not exact pixels.

## How the count changed

The [published alpha.4 count](https://github.com/TannerMidd/pi-pocket-desktop/blob/b835e26/docs/parity.md#method) compared `a9368a6` with web `0.36.1`. The comparison with `0.36.7` rechecked the old gaps and identified 14 previously full rows that covered only part of the web workflow. Lower area scores reflect these corrections, not necessarily lost functionality.

| Step | Full | Partial | Missing | Points |
|---|---:|---:|---:|---:|
| Published alpha.4 count | 457 | 13 | 8 | 463.5 |
| Count Appearance as full and correct 14 full rows to partial | 444 | 26 | 8 | 457 |
| Alpha.9: complete 7 of those partial rows | 451 | 19 | 8 | 460.5 |
| Alpha.9: add 4 full and 1 partial voice-related features that were missing | 455 | 20 | 3 | 465 |

- **Appearance:** The combined layout and motion row now includes Floating and Board placement for PiP and Fluid motion. Code ligatures are a different row.
- **Seven corrected rows now full:** all sidebar tags; launcher search by tags and server themes; conversation-only text size from 10 to 32 px in half-pixel steps; structured diff fences; `/pip text` with retry; inline quotes in their original position; and PNG, PDF, PPTX and HTML export. Large or incomplete patches keep the colored source view.
- **Seven corrected rows still partial:** inline artifacts, HTML file preview, PiP attachments and quotes, PiP model selection, Design comparison, Design checks and design-system reading. The other partial features in the table were already partial or, for spoken replies, missing.
- **Voice:** The Assistant turn (ask, follow the answer and show the waveform), the hold-to-talk shortcut and voice interface, Assistant settings and Pippen setup now count as full. Spoken replies count half. The original Voice area also includes Hush dictation, Hush setup and saving a PiP attachment draft. Saving a draft is distinct from the floating PiP attachment controls.
- **No extra rows:** The shared Providers workspace, compact model picker, Peeks strip and visibility updates, additional layout controls and artifact confirmations improve existing workflows. They do not increase the denominator or earn duplicate points.

## Method and limits

- Keep the same 499 UI rows and area assignments. Exclude 19 browser- or mobile-only rows. **Open in new tab** stays in scope. Do not count protocol endpoints again as UI features.
- Of the remaining 480 rows, two in the app shell still need live checks: message box keyboard behavior and the dock above the message box. Exclude both from the 478 measured rows. Counting both as missing would give 465 / 480 = 96.875 %, or **96 %** rounded down.
- Score full as 1, partial as ½ and missing or broken as 0. Divide each area’s points by its own measured count and round down to a whole percent. Use the total points, not an average of area percentages, for the overall result.
- This is an update of the earlier feature list, not a new inventory of every web change. Static pictures, links and built-in ports do not replace interactive rendering or arbitrary JavaScript hooks. Defects are not separate rows. A 100 % area can still have defects.
- The [alpha.9 release notes](../.github/release-notes/v0.1.0-alpha.9.md) describe the implementation and test limits, including simulated audio. This count does not certify physical microphones, speakers or cross-platform behavior.
