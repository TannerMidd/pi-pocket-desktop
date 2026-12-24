# Pi Pocket Desktop

A native desktop app for [Pi Pocket](https://github.com/TannerMidd/pi-pocket), written in Rust with the [Rune](https://github.com/anomalyco/rune) UI toolkit.

[![CI](https://github.com/TannerMidd/pi-pocket-desktop/actions/workflows/ci.yml/badge.svg)](https://github.com/TannerMidd/pi-pocket-desktop/actions/workflows/ci.yml)
[![MIT license](https://img.shields.io/badge/license-MIT-7ca3d2)](LICENSE)

> [!WARNING]
> Alpha: expect defects. Linux x86_64 is tested live. One person ran the Windows build (`v0.1.0-alpha.2`): it installed, drew its window, connected to a remote server, and streamed. No person has run the macOS build.

<p align="center">
  <img src="docs/images/hero.png" alt="Pi Pocket Desktop: the lead session 'Checkout release' with 3 linked sessions at work under it in the Priority sidebar, its plan in the transcript, and the team bar showing '3 working' above the message box." width="100%">
</p>

## What it does

- Connects to a Pi Pocket server on this computer, on your network, or over Tailscale, or starts its own.
- Shows sessions in Priority, Recent, Folders, and Archived views, with tags, pins, search, and bulk select.
- Streams the transcript: Markdown, tables, code, and tool steps. Approvals, Reply, and Ask PiP work in place.
- Shows linked sessions under their lead session. The team bar lists the subagents, jobs, and approvals of the open session.
- Has the Running, Subagents, and Family boards.
- On servers with the Things API, [All widgets](docs/widgets.md) manages reusable HTML, versions and access. On macOS, **Run** opens a widget in the app: at the left, the right or the bottom, below the session list, floating, or in its own window. On other systems, **Run in browser** opens the signed-in web app.
- Has the inspector tabs of the web app: Files, Changes, People, Peeks, Agents, Web, and PiP.
- Opens sessions, actions, and themes from one launcher (<kbd>Ctrl</kbd>+<kbd>K</kbd>, <kbd>Cmd</kbd>+<kbd>K</kbd> on macOS).
- Uses the server's looks and palettes, and bundles the theme fonts.
- Works with the keyboard: every main action is a Tab stop, and <kbd>F6</kbd> moves between panes.
- Stops the servers that it started when you quit.
- Updates itself from the GitHub releases, after a checksum check (the `.deb` and the archives give you the install command).

<p align="center">
  <img src="docs/images/agents.png" alt="The Agents panel beside the transcript: 4 running sessions, each with Stop and Open, and buttons for the full board and the Running board." width="85%">
</p>

## Install

Download a file and `SHA256SUMS` from the [releases page](https://github.com/TannerMidd/pi-pocket-desktop/releases). Each file includes Node.js and the Pi Pocket server.

| Platform | Package | Other file | Status |
|---|---|---|---|
| Linux x86_64 | `pi-pocket-desktop-x86_64.AppImage` (no install), or `pi-pocket-desktop_<version>_amd64.deb` (Debian, Ubuntu) | `pi-pocket-desktop-linux-x86_64.tar.gz` with `install.sh` | Tested live |
| macOS, Apple silicon | `pi-pocket-desktop-macos-arm64.dmg` | `pi-pocket-desktop-macos-arm64.tar.gz` | Tests pass on CI; not run by a person |
| Windows x64 | `pi-pocket-desktop-windows-x64-setup.exe` (for your user, no admin rights) | `pi-pocket-desktop-windows-x64.zip` | Tests pass on CI; one person ran alpha.2 on Windows 10 |

> [!IMPORTANT]
> The app uses the same data folder as Pi Pocket, `~/.pi-pocket`. Make a copy of it before the first start.

The macOS package is for Apple silicon (M1 or newer). There is no package for Intel Macs; the last one is in `v0.1.0-alpha.2`.

Check the download with `sha256sum --ignore-missing -c SHA256SUMS` (macOS: `shasum -a 256`; Windows: `Get-FileHash`).

- **Linux:** `chmod +x pi-pocket-desktop-x86_64.AppImage`, then run it. For the `.deb`: `sudo apt install ./pi-pocket-desktop_<version>_amd64.deb`.
- **macOS:** open the `.dmg` and drag **Pi Pocket Desktop** to Applications. The app is not notarized: at the first start, open **System Settings > Privacy & Security** and click **Open Anyway**.
- **Windows:** run the setup program. It is not signed: in SmartScreen, select **More info**, then **Run anyway**. Smart App Control (Windows 11) can block the unsigned setup program and the app itself, with no **Run anyway** button.

Each step, the archives, and uninstall: [docs/install.md](docs/install.md).

Updates: at start and every 6 hours, the app asks GitHub (`api.github.com`) for the newest release, with no token and no data about you. The AppImage, the macOS app, and the Windows setup install update in 1 click. For the `.deb` and the archives, the app downloads and checks the file and shows the command to install it. To turn the check off, clear **Check for new versions automatically** in **Update Pi Pocket**.

## Connecting to a server

At start, the app uses the server in `--url` or `PI_POCKET_URL` (access key in `PI_POCKET_TOKEN`). Without one, it connects to a Pi Pocket server that runs for your user on this computer, and if there is none, it starts its own local server. To change servers later, run **Connect to Server** from the launcher.

**Connect to Server** asks for the server's address and its **access key**. The key is the `token` part of the sign-in link that the server prints when it starts (`http://<host>:<port>/login?token=<key>`). For a server in Docker, run `docker compose logs pi-pocket | grep '/login?token='`. The app does not find a server in Docker by itself: use **Connect to Server** for it. `--access lan|tailscale|tailscale-serve|cloudflare` opens the app's own server to other devices; anyone who can steer Pi can run commands as your user ([security model](https://github.com/TannerMidd/pi-pocket/blob/main/SECURITY.md)).

## Keyboard shortcuts

<kbd>Mod</kbd> is <kbd>Cmd</kbd> on macOS and <kbd>Ctrl</kbd> elsewhere. Full list: [docs/shortcuts.md](docs/shortcuts.md), or <kbd>?</kbd> in the app.

| Keys | Action |
|---|---|
| <kbd>Mod</kbd>+<kbd>K</kbd> | Launcher |
| <kbd>Alt</kbd>+<kbd>N</kbd> | New session |
| <kbd>Alt</kbd>+<kbd>1</kbd> … <kbd>9</kbd> | Jump to a session |
| <kbd>Mod</kbd>+<kbd>B</kbd> | Fold the sidebar |
| <kbd>Mod</kbd>+<kbd>F</kbd> | Find in this session |
| <kbd>F6</kbd> | Next pane |
| <kbd>Esc</kbd> <kbd>Esc</kbd> | Stop Pi |

## Build from source

Rust 1.85 or newer, and on Linux the packages listed in [docs/building.md](docs/building.md), which also has the test commands and the crate layout.

```sh
git clone https://github.com/TannerMidd/pi-pocket-desktop.git
cd pi-pocket-desktop
cargo run --release -p pp-desktop
```

## Status

Current pre-release: [v0.1.0-alpha.15](https://github.com/TannerMidd/pi-pocket-desktop/releases/tag/v0.1.0-alpha.15).

Linux x86_64 is tested live. An isolated test showed an in-app update from the published `v0.1.0-alpha.2` AppImage to `v0.1.0-alpha.3` on Linux. One person ran `v0.1.0-alpha.2` on a Windows 10 work PC: it installed, drew its window, connected to a remote server, and streamed. The macOS and Windows builds pass their tests on CI. Not tested: the Windows taskbar icon (alpha.3 adds one), the macOS `.dmg`, updates on Windows and macOS, Smart App Control, real GPUs and HiDPI screens, X11, and the Cloudflare tunnel.

**Feature parity: 97 %** for Desktop `v0.1.0-alpha.9` (`b835e26`) against the Pi Pocket `0.36.7` web app (`0505ffc9`). Of 478 features checked in the source, 455 are full, 20 are partial and 3 are missing. Partial features count half: 465 / 478, rounded down. Two more features await live checks. This measures feature coverage, not the absence of defects.

| Area | Parity |
|---|---:|
| Models and providers | 100 % |
| App shell, launcher, shortcuts | 100 % |
| Inspector panels | 98 % |
| Composer | 98 % |
| Transcript and approvals | 98 % |
| Settings, account, people | 97 % |
| Linked sessions and agents | 97 % |
| Sessions and sidebar | 96 % |
| Looks and themes | 95 % |
| Extensions | 93 % |
| Voice | 91 % |
| Design canvas | 76 % |

Alpha.9 adds Assistant mode, Pippen setup and spoken replies. Use the web app to replay a spoken reply, run interactive HTML, edit a rendered Design page, open a session in a new tab or use third-party JavaScript interfaces. [See the counts, remaining gaps and method](docs/parity.md).

Report defects in an [issue](https://github.com/TannerMidd/pi-pocket-desktop/issues) with your OS, desktop, GPU, and screen scale.

## License

[MIT](LICENSE). The [bundled fonts](assets/fonts/) use the SIL Open Font License. The release bundles include Node.js, the Pi Pocket server, and Rust crates under their own licenses: see [THIRD-PARTY-NOTICES](THIRD-PARTY-NOTICES).

[Contributing](CONTRIBUTING.md) · [Security policy](SECURITY.md)
