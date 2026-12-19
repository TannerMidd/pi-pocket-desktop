# Feature parity with the Pi Pocket web app

Measured 2026-12-18 on `v0.1.0-alpha.1`, against the web app of `pi-pocket@0.36.1`. This count predates `v0.1.0-alpha.2` and `v0.1.0-alpha.3`; there is no newer count.

**Overall: 90 %** (419 full, 23 partial, and 36 missing, of 478 measured features).

## Method

- The base is a feature list made by reading the code of the web app and of this app. Each feature is 1 row: 499 rows. 20 rows are browser-only and do not apply, so 479 rows are web features.
- A feature that is present counts 1, a partial feature counts 0.5, and a missing or broken feature counts 0.
- 2 features were not checked and are not in the figure. If they counted as missing, the figure is 89 %.
- Some features are counted lower than their fix suggests, because the desktop does only part of what the web does: third-party extension web pages (0: the app shows a notice and opens the web app), the design preview (0.5: a static picture, with Open in Browser), HTML and SVG code blocks (0.5: SVG has a preview, HTML does not run), and theme fonts (0.5: no ligatures).
- "Open in new tab" counts as missing.
- Each percentage is (full + 0.5 × partial) ÷ measured features, rounded down.
- The figure counts features, not defects. Defects found after the count (layout, keyboard, and platform details) are not in it. A 100 % area can still have defects.

## By area

| Area | Features | Full | Partial | Missing | Parity | What is missing |
|---|---:|---:|---:|---:|---:|---|
| Models, providers, usage | 27 | 27 | 0 | 0 | 100 % | nothing in the list |
| Inspector panels (Browser, Files, Changes) | 31 | 31 | 0 | 0 | 100 % | nothing in the list |
| Composer | 40 | 38 | 1 | 1 | 96 % | extension buttons in the message box |
| Transcript, approvals, and cards | 129 | 117 | 10 | 2 | 94 % | reactions, the Ask someone sheet, parts of extension surfaces |
| Settings, account, people | 46 | 42 | 2 | 2 | 93 % | notification settings, the local models sheet |
| Linked sessions and agents | 49 | 45 | 2 | 2 | 93 % | PiP attachments, voice assistant mode |
| App shell, Home, launcher, shortcuts, notifications | 39 | 35 | 2 | 2 | 92 % | rail pins, panel layout for each session |
| Sessions and sidebar | 64 | 57 | 2 | 5 | 90 % | folder picker options, extension row actions |
| Extensions (sheet, gallery, extension UI) | 22 | 15 | 0 | 7 | 68 % | third-party extension UI, gallery share and review |
| Looks and themes | 10 | 6 | 1 | 3 | 65 % | layout options, ligatures, status line order |
| Design canvas | 15 | 6 | 3 | 6 | 50 % | editing tools, design system editor |
| Voice and speech | 6 | 0 | 0 | 6 | 0 % | not in this alpha |

## Not in this alpha

- Voice: dictation, spoken replies, the voice assistant mode, and the local models (Pocket Models) sheet. Voice is deferred until the owner says otherwise.
- The Design canvas editing tools: device sizes, compare, present, comments, the text edit and tweak docks, and design system publish and export.
- Third-party extension web pages: the app shows a notice and opens the web app. The extension page address is also not in this alpha.

Being worked on: the design canvas editing tools, third-party extension pages, the design system editor, notification settings, and the status line item order.
