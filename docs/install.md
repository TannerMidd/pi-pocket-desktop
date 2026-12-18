# Install

Download your platform's file and `SHA256SUMS` from the [releases page](https://github.com/TannerMidd/pi-pocket-desktop/releases). Each file holds the app, Node.js v26.13.1, and Pi Pocket server 0.36.1. Each also holds `LICENSE` (MIT) and `THIRD-PARTY-NOTICES`, the licences of the fonts, libraries and Node.js that it ships; `install.sh` puts both in `~/.local/share/pi-pocket-desktop/`.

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
grep ' pi-pocket-desktop-macos-arm64.tar.gz$' SHA256SUMS | shasum -a 256 -c   # or macos-x64 on Intel
tar -xzf pi-pocket-desktop-macos-arm64.tar.gz
xattr -dr com.apple.quarantine pi-pocket-desktop-macos-arm64
cd pi-pocket-desktop-macos-arm64
./pi-pocket-desktop
```

There is no installer and no `.app` yet. The app runs from the folder, from Terminal, next to its `node/` and `server/` folders.

The build is not signed by a developer and not notarized. A browser marks the download as quarantined, and Gatekeeper then blocks the first start ("Apple could not verify “pi-pocket-desktop” is free of malware …"). The `xattr` line above removes that mark from the extracted folder; run it only if you trust the download. If you already saw the message, run the `xattr` line and start the app again, or open **System Settings → Privacy & Security** and click **Open Anyway** below the message about `pi-pocket-desktop`.

Without a `.app`, macOS does not show the app's notifications.

## Windows x64

In PowerShell, in the folder of the download:

```powershell
Get-FileHash pi-pocket-desktop-windows-x64.zip -Algorithm SHA256   # compare with the line in SHA256SUMS
Unblock-File pi-pocket-desktop-windows-x64.zip
Expand-Archive pi-pocket-desktop-windows-x64.zip -DestinationPath C:\PiPocketDesktop
C:\PiPocketDesktop\pi-pocket-desktop-windows-x64\pi-pocket-desktop.exe
```

There is no installer yet. The app runs from the folder, next to its `node` and `server` folders.

- **Extract to a short folder** such as `C:\PiPocketDesktop`. Some files of the bundled server have paths of up to 195 characters, so below a deep folder (for example `Downloads` with a long user name) Windows can refuse to extract them.
- **SmartScreen:** the build is not signed. `Unblock-File` removes the download mark; run it only if you trust the file. Without it, Microsoft Defender SmartScreen can show "Windows protected your PC": select **More info**, then **Run anyway**.
- **Visual C++ runtime:** the app needs the Microsoft Visual C++ Redistributable 2015-2022 (x64). Most PCs have it. If Windows says that `VCRUNTIME140.dll` was not found, install `vc_redist.x64.exe` from <https://aka.ms/vs/17/release/vc_redist.x64.exe>.
- **Console window:** a console window opens with the app and shows its log. Closing it closes the app.

## Uninstall

- Linux: delete `~/.local/bin/pi-pocket-desktop`, `~/.local/share/pi-pocket-desktop/`, `~/.local/share/icons/hicolor/scalable/apps/pi-pocket-desktop.svg`, and `~/.local/share/applications/pi-pocket-desktop.desktop`.
- macOS and Windows: delete the extracted folder.
- Preferences: the app keeps them in `~/.config/pi-pocket-rune/prefs.json` on Linux and macOS, and in `%APPDATA%\pi-pocket-rune\prefs.json` on Windows. Delete that `pi-pocket-rune` folder too.
- Your Pi Pocket data in `~/.pi-pocket` stays.
