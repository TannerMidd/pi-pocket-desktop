# Feature parity with the Pi Pocket web app

Measured 2026-12-19 on `v0.1.0-alpha.4` (commit `a9368a6`), against the web app of `pi-pocket@0.36.1`.

**Overall: 96 %** (457 full, 13 partial, and 8 missing, of 478 measured features).

## Native changes against web 0.36.7 (not a recount)

- **Gated:** Opening Design, changing a viewport, picking a version or slide, and comparing versions no longer export files. Live preview is unavailable. Open in Browser shows the selected artifact. Canvas and Compare can show static snapshots from explicit PNG exports only.
- **Export and checks:** Explicit exports write to the session folder and can replace files. Only deck PNG requests include a slide. Save locally downloads the returned relative path. Compare lists all versions. Check and Fix use the selected mode and server preset; custom and rotated sizes use a nearest preset, not exact pixels. Reports are tied to the session, artifact, version, mode, canvas size, preset and known system revision. There are no rendered finding pins.
- **Artifacts:** Delete and Revoke require confirmation. Steering permits deletion in accessible sessions; sharing requires unrestricted session access. Open in Design keeps the origin and version. Interactive HTML and the state bridge remain unavailable.
- **PiP:** Floating and Board model and thinking requests are separate from normal configuration. `/pip` opens PiP; `/pip text` waits for its target and keeps failed questions for retry. Placement changes carry draft text, a PiP quote and session attachments. Floating drop, paste, image display and picker features remain partial.
- **Voice:** Pocket Models includes Pippen voice setup. With PiP available, Assistant mode uses Hush for hold-to-talk and can read replies aloud with Pippen. Settings → Assistant & Voice lets you change the shortcut and turn on spoken replies. The default shortcut is `Alt+Space` on Linux, `Option+Space` on macOS and `Ctrl+Shift+Space` on Windows.
- **Shell:** Sidebar rows show all tags. Launcher searches include tags and server looks and palettes. Desktop and server palettes use the same colors for swatches and preview. Classifier Hub offers an owner-only Open action. This does not add arbitrary extension UI or CSS support.
- **Appearance:** Top bar, Places and Under Pi’s answers join the composer and status line layout controls. Each group saves order and visibility separately. Fixed controls stay available. Conversation text accepts 10–32 px in half-pixel steps without changing shell controls.
- **Reply:** Inline quotes stay between the words around them in the draft and sent message. Backspace beneath a quote marks it, then removes it. Separate quotes still use strips.
- **Peeks:** A saved toggle shows a column or compact strip alongside the session. Waiting calls outside the visible tiles have jump controls. Live subscriptions follow visible tiles and agents after scrolling settles, and pause when the window loses focus.
- **Markdown:** Finished `diff` and `patch` fences with complete hunks show a read-only comparison with file and hunk headers, line numbers, Copy and a source toggle. Fragments and patches over 1,500 lines or 512 KiB keep the colored source view.
- **Packaging:** Fresh bundles and managed installation use 0.36.7. Compatibility remains `>=0.36.1, <0.37.0`. Changing the pin does not replace an existing compatible managed server.

## Method

The measurements and gaps below describe `v0.1.0-alpha.4`, not the native changes listed above.

- The base is a feature list made by reading the code of the web app and of this app. Each feature is 1 row: 499 rows. 19 rows are browser-only and do not apply (20 originally; "Open in new tab" is counted as missing), leaving 480 web features.
- A feature that is present counts 1, a partial feature counts 0.5, and a missing or broken feature counts 0.
- 2 features were not checked and are not in the figure. If they counted as missing, the figure is still 96 % (96.56 %, rounded down).
- Some features are counted lower than their fix suggests, because the desktop does only part of what the web does: third-party extension browser-JS UI (0: the app shows a notice and opens the web app; declarative slots and native ports count where present and stay 0.5 where third-party JS hooks remain unsupported), the Design canvas preview (0.5: a static picture, with Open in Browser) and interactive DOM editing tools (comments element pin picker, click-to-edit on rendered HTML, full-screen present mode: 0.5 each), HTML and SVG code blocks (0.5: SVG has a preview, HTML does not run), theme fonts (0.5: no code ligatures, a Rune upstream limit), and Appearance layout/motion options (0.5: PiP floating/board mode and Fluid spring motion omitted).
- "Open in new tab" counts as missing.
- Each percentage is (full + 0.5 × partial) ÷ measured features, rounded down.
- The figure counts features, not defects. Defects found after the count (layout, keyboard, and platform details) are not in it. A 100 % area can still have defects.

## By area

| Area | Features | Full | Partial | Missing | Parity | What is missing |
|---|---:|---:|---:|---:|---:|---|
| Models, providers, usage | 27 | 27 | 0 | 0 | 100 % | nothing in the list |
| Inspector panels (Browser, Files, Changes) | 31 | 31 | 0 | 0 | 100 % | nothing in the list |
| App shell, Home, launcher, shortcuts, notifications | 39 | 39 | 0 | 0 | 100 % | nothing in the measured list (2 rows unmeasured) |
| Composer | 40 | 39 | 1 | 0 | 98 % | third-party composer extension buttons, UI order editor |
| Transcript, approvals, and cards | 129 | 126 | 2 | 1 | 98 % | voice assistant turns, HTML code-fence execution, third-party surface components |
| Settings, account, people | 46 | 44 | 2 | 0 | 97 % | Pocket Models sheet (Pippen voice card; Hush dictation progress and local Pulse Nano classifier are present), third-party extension menu hooks |
| Linked sessions and agents | 49 | 48 | 0 | 1 | 97 % | voice assistant mode |
| Sessions and sidebar | 64 | 61 | 1 | 2 | 96 % | "Open in new tab", third-party extension row and select-bar actions |
| Extensions (sheet, gallery, extension UI) | 22 | 20 | 1 | 1 | 93 % | third-party browser-JS extension UI, direct `?ext=` web screen addresses |
| Looks and themes | 10 | 8 | 2 | 0 | 90 % | code ligatures, PiP floating/board mode, Fluid spring motion |
| Design canvas | 15 | 11 | 4 | 0 | 86 % | interactive HTML preview, DOM element pin picker, click-to-edit on rendered HTML, full-screen present mode |
| Voice and speech | 6 | 3 | 0 | 3 | 50 % | spoken replies (Pippen), voice assistant mode settings, Pippen setup sheet (Hush dictation, Hush setup sheet, and the PiP attachments draft row in this section are present) |

## Not in alpha.4

- Voice beyond Hush dictation: spoken replies (TTS / Pippen), voice assistant mode (`/api/pip/ask`, hold-to-talk shortcut), and the Pippen voice card in Pocket Models. Native Hush dictation (mic button, `Alt+V`, streaming) and the Pocket Models sheet (Hush Lite Moonshine, Accurate Parakeet v2, and Multilingual Parakeet TDT 0.6B v3 tiers with download progress, plus local Pulse Nano classifier setup) are in this alpha.
- Interactive browser-side Design canvas tools: live interactive HTML preview, DOM element pin picker for comments, click-to-edit text on rendered HTML, and full-screen present mode (handled via Open in Browser / Present in Browser). Native Design Studio tools (viewports/swap/zoom, version compare, Tweaks and Text edits docks, deck slide bar, batch comment resolve, design system editor, publish docs, and export code) are in this alpha.
- Third-party extension browser-JS UI: the app shows a notice and opens the web app. Direct `?ext=` extension page addresses are also not in this alpha.
- "Open in new tab" / split view, HTML code-fence execution, code ligatures (Rune upstream), and Appearance PiP floating/board mode and Fluid spring motion.

At the time of the count, spoken replies, voice assistant mode, direct `?ext=` web addresses in `pi-pocket`, and code ligatures in Rune were in progress or deferred.
