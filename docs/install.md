# Install

Download your platform's file and `SHA256SUMS` from the [releases page](https://github.com/TannerMidd/pi-pocket-desktop/releases). Each file holds the app, Node.js v26.13.1, and Pi Pocket server 0.36.1.

> [!IMPORTANT]
> The app uses the same data folder as Pi Pocket: `~/.pi-pocket` (`%USERPROFILE%\.pi-pocket` on Windows). Make a copy of that folder before the first start.

## Linux x86_64

```sh
sha256sum --ignore-missing -c SHA256SUMS
tar -xzf pi-pocket-desktop-linux-x86_64.tar.gz
cd pi-pocket-desktop-linux-x86_64
./install.sh
pi-pocket-desktop
```

`install.sh` needs no root access. It puts the app in `~/.local/bin`, Node.js and the server in `~/.local/share/pi-pocket-desktop/`, and an icon and a menu entry in `~/.local/share/`. `./install.sh --help` lists its options.

## macOS

```sh
grep macos-arm64 SHA256SUMS | shasum -a 256 -c     # or macos-x64
tar -xzf pi-pocket-desktop-macos-arm64.tar.gz      # or -macos-x64 on Intel
cd pi-pocket-desktop-macos-arm64
./pi-pocket-desktop
```

There is no installer and no `.app` yet. The app runs from the folder, next to its `node/` and `server/` folders.

<!-- REL-1: verify -->
The build is not signed or notarized, so Gatekeeper blocks the first start ("Apple could not verify …"). If you trust the download, remove the quarantine flag from the folder and start the app again:

```sh
xattr -dr com.apple.quarantine pi-pocket-desktop-macos-arm64
```

## Windows x64

Compare the hash with the line in `SHA256SUMS`:

```powershell
Get-FileHash pi-pocket-desktop-windows-x64.zip -Algorithm SHA256
```

Extract the zip and run `pi-pocket-desktop.exe` in the `pi-pocket-desktop-windows-x64` folder. There is no installer yet. The app runs from the folder, next to its `node` and `server` folders.

<!-- REL-1: verify -->
The build is not signed, so Microsoft Defender SmartScreen can show "Windows protected your PC". If you trust the download, select **More info**, then **Run anyway**. To clear the download mark first, run `Unblock-File pi-pocket-desktop-windows-x64.zip` before you extract it.

## Uninstall

- Linux: delete `~/.local/bin/pi-pocket-desktop`, `~/.local/share/pi-pocket-desktop/`, `~/.local/share/icons/hicolor/scalable/apps/pi-pocket-desktop.svg`, and `~/.local/share/applications/pi-pocket-desktop.desktop`.
- macOS and Windows: delete the extracted folder.
- Linux and macOS: the app keeps its preferences in `~/.config/pi-pocket-rune/prefs.json`. Delete `~/.config/pi-pocket-rune/` too.
- Your Pi Pocket data in `~/.pi-pocket` stays.
