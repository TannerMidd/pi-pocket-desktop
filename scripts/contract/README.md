# Contract test: `pp-protocol` against the Pi Pocket server (X-03)

The test is `crates/pp-protocol/tests/contract.rs`. Its data is in `crates/pp-protocol/tests/fixtures/`.

## Offline part (every `cargo test`)

- `server-routes-<version>.json`: every route of the pinned server. `extract-routes.mjs` writes it from a
  Pi Pocket checkout.
- The test scans every string literal that starts with a server prefix (`/api/…`, `/a/…`) in
  `crates/*/src/**/*.rs`. It works for one `client.rs` and for a split `client/**`. It infers the HTTP
  method from the call (`get_*`, `post_*`, `put_*`, `delete_*`) or from the one `Method::X` in the `fn`.
- It fails when:
  - a desktop route does not exist on the server (known gaps: `desktop-route-gaps.txt`);
  - a server route is not called and not triaged in `unused-server-routes.txt`;
  - an allowlist line has no ISSUES id (`P-123`, `L-004`, `X-03`, `Q-01`) or `n/a:` reason, or names a
    route that the server does not have.
- A triaged route that the desktop now calls prints a note: remove its line.

## Live part (`--ignored`)

```bash
scripts/contract/live.sh                  # own seeded throwaway server (127.0.0.2, isolated home and data)
scripts/contract/live.sh --data-dir /path/to/throwaway/data   # a throwaway server that already runs
```

The first form needs `PPD_SEED_SERVER`: a script that starts a Pi Pocket server with an isolated home and
data folder and fills it with test data. That script is not in this repository, so this form is for
maintainers. `PI_POCKET_WEB` is the Pi Pocket checkout (default: `../pi-pocket` next to this repo).

It runs `extract-routes.mjs --check` (the fixture must match the checkout), then the live tests:

- every desktop GET route through its `PocketClient` method, and the SSE stream while it views each
  session; a decode error fails;
- the raw JSON is compared with what the types keep; each dropped field must be triaged in
  `unknown-fields.txt` (`(decode)` = a response that does not decode, `(event)` = an SSE event the desktop
  ignores);
- every desktop GET route must have a probe, and every probe must be a desktop route.

`live_server.rs` (end-to-end flow) runs in the same step against the same throwaway server.

## When the server pin changes

1. `node scripts/contract/extract-routes.mjs --web <checkout of the new version>` (writes the new
   `server-routes-<version>.json` and removes the old one).
2. `cargo test -p pp-protocol --test contract`: triage each new route.
3. `scripts/contract/live.sh` with `PI_POCKET_WEB=<that checkout>`: triage each new field.
