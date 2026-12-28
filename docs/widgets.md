# Saved widgets in Desktop

Use **Menu → All widgets**, **Tools → All Widgets**, or search for a widget by name in the launcher. The library belongs to the signed-in server account, not to one conversation. Search by name, owner, description or ID. Choose **Refresh** to update the list.

- Use the star in the library or **Favorite** in the details or widget menu. Favorites appear first, then recent widgets. Up to 6 favorites appear on the rail. Favorites and recents stay on this computer, separate for each server and person.
- Type `@` and the start of a word in a widget name in the message box. Choose a result to insert a link with the widget's ID. This does not grant access or send the message.

A completed widget tool call or a widget message in the transcript has **Open widget** for details and a separate **Run** action. Links such as `[Checklist](/?widget=thg_example&version=2)` also open the details. Reading a message or browsing the library does not run its HTML. Desktop uses a list instead of the web app's preview tiles.

Desktop requires a server with the Saved Widget Things API: Pi Pocket `0.37.0-beta.1` or later, such as the bundled server. Desktop does not show **Widgets** for an older server. A missing widget, a hidden widget and a missing route can all return 404. Reconnect if offline. Desktop does not queue offline widget changes.

## Use a widget

1. Choose **New widget** and paste HTML (up to 2 MiB), or choose **Try a counter** in an empty editor. The widget starts private. Never put secrets in a widget, state or message.
2. **Versions** opens a numbered version. **Latest** follows new versions. Only the newest version can be edited. **Save new version** checks the expected version so a stale edit cannot replace someone else's work. On conflict, copy your edits before returning to the latest version. Closing the sheet discards unsaved edits.
3. The details show a source excerpt and a shared state excerpt. **Copy HTML** and **Copy JSON** copy the full values. While the details are visible, Desktop waits 6 seconds after each reply before it checks state, presence and permissions again. After reconnecting, it reloads the selected version without replaying changes. Version changes never roll back state. The details view is read-only. An ordinary **running** page can read and edit shared state and publish presence, as in the web app.
4. On macOS, **Run** opens the widget in the app: see [Run a widget in the app](#run-a-widget-in-the-app-macos). On all systems, **Run in browser** needs an HTTPS server or a server on this computer. **Copy signed-in link** and **Copy link** need an HTTPS server. **Run in browser** opens the server origin at `/?widget=ID`, with an optional pinned version and the current session ID. For an owner, Desktop asks the server for a one-time sign-in link, so the browser opens signed in; other people sign in there. The Desktop access key is never in the address. Desktop runs this HTML only on macOS and only after **Run**, in the system's web view. The web app runs it in a sandboxed frame. In both, ordinary pages can contact HTTPS sites. Pages that ask for live data have [extra restrictions](#live-data).
5. With a session open, **Send JSON…** shows the destination before sending. A successful send produces a visible attributed entry and delivers the value to Pi. Retrying unchanged JSON in the same form reuses its request ID. The browser bridge is separate.

## Run a widget in the app (macOS)

A widget stays open when you change the session. It is in 1 of 6 places: left of the chat, right of it, below it, below the session list, floating in the app, or in its own window. A change of place moves the live page: it does not load again.

- **Drag the bar** to a place, or out of the app for its own window. Escape puts the widget back. Option stops the snap of a float. The menu on the bar has the same places.
- 2 or more widgets in 1 dock are tabs. Drag a tab to take it out.
- **Fold** makes a pill above the message box. The widget runs on. When a dock does not fit beside the chat, its widgets show as pills until there is room. A click on such a pill opens the widget as a float for now. Its place stays the same.
- The own window stays on top. Its menu can change that. When you close it, the widget goes back to its last place.
- Command+W in an own window does what its red button does, and Command+M minimizes it.
- A page gets each plain key, and Command+A, C, X, V, Z, and Shift+Z edit its text. A key that it does not use does nothing in the app.
- Option+W goes to the next widget. On a bar: Enter opens the menu, F folds, the arrows move a float or change the tab, and Shift with the arrows changes the size of a float. On the edge of a dock, the arrows change its size.

The page is in a process of its own, with no cookies and no storage. It never gets the server address or your access key. A message to Pi and a link to another site need a yes from you. Sign-out closes all widgets.

**After a quit**, each widget comes back in its place, with its size, its tab, and its fold. Its own window comes back on a screen that is there. Nothing takes the keyboard, and a page needs a click before it can play a sound. The app keeps the places and the device memory of each widget in its settings file, for each server and person. Sign-out removes them. The app does not store a text that a widget did not save. When you close a widget and open it again, it offers the text, until you quit. A text above 20,000 characters cannot be kept, so **Close** asks first. Before a quit or an app update that would lose one, it names the widget and asks.

**A new version** loads by itself only when the page has nothing to lose. When a text is not saved, or when the page saves, plays, or does not answer, the old page stays and shows **New version ready**. **Load** changes it, and your text waits in the line **Not saved**. When something cannot go along, such as a password, a recording, or a text above 20,000 characters, the app asks before it loads. **Run** with another version of an open widget works the same way.

**Messages to Pi.** A visible widget can ask to send JSON. Review the message and the session name and ID. The first target is the session on screen, with a warning if it is archived. **Choose session…** selects another one without sending. With a board or the home screen open, choose or open a session first. **Send to Pi** is a separate confirmation. **Cancel** sends nothing. To ask Pi to change a widget, open a session and use **Change with Pi…** in the widget menu. Describe the change in your message box, review it and send.

**With an older server.** The page script comes from the server. A server before Pi Pocket `0.37.0-beta.5` does not report which text is not saved. Then no widget sleeps, and a new version always waits for **Load**. If you typed in the page since it loaded, **Load**, **Reload**, and **Close** ask 1 time, also when the widget saved the text. Limit: a quit does not ask, because the app cannot know whether the text is saved. A text that the widget did not save is then lost.

**Alerts.** A widget can ask for you: its pill or its tab gets a mark. The first time, the app asks if that widget may alert you with a sound. After **Allow**, the app plays a short sound, at most 1 time in 10 seconds, and shows a notification while another app is in front. The text has at most 120 characters. The menu of the widget can change your answer.

**Sleep.** At most 10 pages run. Above that, the hidden widget that you did not look at for the longest time sleeps: its page closes, and its pill keeps the value and the time. It starts again when you open it. A page stays awake while it played a sound in the last minute, saves, asks you something, or holds a text that is not saved, a recording, a password or a file. With a server that does not have this function, no page sleeps.

**Not saved.** After a wake, a new version, a reload, or a close, a widget starts with the shared data only. A text of yours that nothing saved waits in a line above it. **Put back** gives it to the widget, as if you typed it now. **Drop** deletes it. The line shows the newest text of each field. An older one comes after it. When its field is gone, the line has **Copy**. Ticks and choices that the widget did not save are not kept.

### Live data

Use the bundled Pi Pocket `0.37.3` or a compatible server with live widgets (`0.37.2` or later). A page declares `<meta name="pocket-live" content="1">` before its first style or script. It can then use `pi.live.watch({version: 1, topics: ["agents", "jobs"]}, callback)`. The 4 topics are **agents** (sessions, agents, names, models and states), **usage** (tokens and estimated cost), **jobs** (background job counts) and **events** (handoffs). The server limits the data to what you can see. It does not send message bodies, paths, commands or approval details in this feed.

- The app names the widget, version and requested topics before you allow access. Choose **Not now** or **Allow**. Use **⋯ → Live data…** to reconsider, or **Revoke live data** to end the grant for your account across tabs. A new version needs permission again. Trust the scripts before you allow them to read your data.
- Revocation blocks delivery on this device immediately, even if a widget changes topics, closes or reconnects. Desktop remembers an unconfirmed revocation for that account after a restart. If the server does not confirm it, the widget shows **Retry**. Reconnect if necessary, open the widget again and choose **Retry**. Until the server confirms, other devices might still have access.
- When the connection drops, the callback gets `offline` with no data. A reconnect starts a new snapshot, not a history of missed events. Each handoff comes once.
- **Only pages with that declaration** start under a policy that blocks external resources and ordinary network requests, even if you decline. They cannot write shared state or publish presence. Error reports stay local. Device memory is separate for each live version, and unsaved text does not move to another page. `pi.send` still needs your confirmation. These limits reduce the risk of disclosure; they do not make an untrusted script safe.
- Desktop checks live device memory more strictly than the web app. It saves a live page's memory only while the server allows live data. Before a reload receives that memory, the server must confirm the same account, widget, version, page hash and **every topic** previously read by that page. An offline or failed check does not release the value or delete it. A missing grant or revocation clears live memory. Reload after restoring access to start saving again.
- Ordinary pages keep HTTPS requests, shared state writes, presence and error reporting. They cannot subscribe to live data. Your device memory stays on this computer, scoped to the server and person, with up to 100 recently written widget or live-version entries.

### Private WebKit settings

The app uses 2 names that are not in Apple's public headers. It asks the system for each one before it uses it.

- `_setHiddenPageDOMTimerThrottlingEnabled:` of `WKPreferences`, set to off: a hidden widget keeps the speed of its timers. Without it, they run 1 time each second.
- `_isPlayingAudio` of `WKWebView`: a widget that plays does not sleep. Without it, no widget sleeps.

On macOS 13, WebKit also has no public setting that keeps a hidden page running (`inactiveSchedulingPolicy`, from macOS 14). A folded widget can pause there.

## Access

The server decides each person's rights. A viewer can read source and use shared state. Participants and editors can publish versions. Admins can change the name and description, set private, session or all-signed-in visibility, grant or remove individual roles, create and revoke public links, and delete. Individual role changes apply immediately. A failed save or a grant or link change keeps your name and visibility draft. If the settings revision changes, copy your edits before choosing **Discard edits and reload**. **Copy signed-in link** gives a link to the selected version or to Latest. It does not grant access or choose a session. A public link instead lets anyone see and run the HTML without signing in. It has no widget bridge, shared state, presence, sends or live data. It defaults to the selected version for 1 day. You can choose 7 days, 30 days or until revoked, and optionally follow the latest version, including future scripts. Expiry times are in UTC. Private visibility does not revoke individual grants or public links. Deletion removes the entire widget and its links, not prior transcript messages.

## Native integration check (Linux)

Use a matching Pi Pocket checkout with dependencies installed and Node on PATH. From this Desktop checkout:

```sh
PPD_WIDGET_CHECKOUT=/path/to/pi-pocket cargo test --locked -p pp-desktop --features dev-tooling -- widget_disposable_server --ignored --test-threads=1
```

This starts the checkout's disposable `test/serve.ts` on an ephemeral loopback port. The test drives Rune headlessly through Desktop's worker and HTTP client. It checks creation, editing, history, state, links, timed access revocation, simulated reconnects, an attributed send and deletion, then stops the server. It does not launch a browser or test the OS window manager.
