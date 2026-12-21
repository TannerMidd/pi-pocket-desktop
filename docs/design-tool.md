# Desktop Design tool

The [published parity table](parity.md) describes alpha.9 against server 0.36.7. It does not include the new Design render routes. This page describes the new desktop client with the matching server contract: stateless snapshots and hits (server commit `442a166a`), and interactive sessions (`0473eae4`). The server must have the Design extension and its Chromium renderer available.

## What runs where

| Action | Desktop behavior |
|---|---|
| Select a design, version, slide or device | Request a PNG and page geometry. Changes to size, rotation, mode, slide or tweaks select a different preview. Refresh retries without exporting. |
| Compare or preview a variation | Request the chosen versions independently. Compare panes have separate zoom and scroll controls. These are not live browser sessions. |
| Inspect, Comment or Pick text | Select a point in the preview. The server resolves the element or enclosing editable text block. A stale response cannot populate a different version's draft. |
| Run | Start an isolated interactive page. Interact sends pointer, wheel and keyboard input to the page. Inspect and the pick tools do not click through. Go opens a bundle HTML path; a blank path returns to the root. |
| Preview text | In Run, choose Pick text, select a text block, enter replacement text and select Preview text. Revert all previews or Stop removes the overrides. Queue edit records a separate request for Pi. |
| Present | A person who can steer gets a presentation-only session. A viewer uses read-only slide snapshots. Use Left, Right, Space, Home, End or the navigation controls. Escape returns to the deck. |
| Check | Show the current viewport's report and numbered bounds on one snapshot. Only people who can steer can accept findings or apply exact fixes. The fix route does not support a custom size or a selected slide. |
| System | Search all token modes, read guidelines and component references, compare modes, preview component states, and undo or redo unsaved edits across fields. |

## Persistence and fallback

Opening a preview does not create a session file. **Export** writes a file in the session folder; **Save locally** downloads the result. Comment submission, saving tweaks and saving System edits are separate actions. Live text overrides do not change the saved design or its exports.

An interactive page can save personal page state through the server bridge. A follow-up from the page appears in the Design tool. **Copy to composer** inserts it for review and never sends it. Stop, leaving the live stage, or switching the design closes its command channel. The server also enforces idle and lifetime limits.

Older servers do not have the snapshot or session routes. An existing exported PNG and **Open in Browser** remain available when applicable. A person who can steer can run the older preset-based check when the snapshot request fails. It uses the nearest preset for custom and rotated sizes. Viewers cannot start an interactive session or use the preset write-permission routes.

The native stage shows frames returned by the server after commands, not a continuously streaming browser. Page animations between commands and clipboard paste into the live page are not covered by this input path.
