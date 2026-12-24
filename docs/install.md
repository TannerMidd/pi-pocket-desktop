# Install

Download your platform's file and `SHA256SUMS` from the [releases page](https://github.com/TannerMidd/pi-pocket-desktop/releases). Each package and archive holds the app, Node.js v26.15.1, and Pi Pocket server 0.37.0-beta.5. Each also holds `LICENSE` (MIT) and `THIRD-PARTY-NOTICES`, the licences of the fonts, libraries and Node.js that it ships; `install.sh` puts both in `~/.local/share/pi-pocket-desktop/`.

> [!IMPORTANT]
> The app uses the same data folder as Pi Pocket: `~/.pi-pocket` (`%USERPROFILE%\.pi-pocket` on Windows). Make a copy of that folder before the first start.

## Linux x86_64

There are 3 Linux files. Each holds the same app, Node.js and server.

| File | For | Needs root |
|---|---|---|
| `pi-pocket-desktop-x86_64.AppImage` | Most distributions: 1 file, no install | No |
| `pi-pocket-desktop_<version>_amd64.deb` | Debian, Ubuntu and their derivatives | Yes |
| `pi-pocket-desktop-linux-x86_64.tar.gz` | Any distribution, with `install.sh` | No |

All 3 need glibc 2.35 or newer (Ubuntu 22.04, Debian 12, Fedora 36, RHEL 9 or newer), a Wayland or X11 desktop, and a Vulkan driver. Without a Vulkan driver the window uses the CPU renderer, which is slower. On an older system the app stops with `` version `GLIBC_2.35' not found ``: use a newer distribution.

### AppImage

```sh
sha256sum --ignore-missing -c SHA256SUMS
chmod +x pi-pocket-desktop-x86_64.AppImage
./pi-pocket-desktop-x86_64.AppImage
```

In a file manager: open the file's properties, allow it to run as a program, then double-click it.

The AppImage is not signed. There is no warning dialog on Linux; the only step is to make the file executable.

If it stops with `Cannot mount AppImage, please check your FUSE setup.`, install the `fuse3` package (it gives `fusermount3`; Ubuntu and Debian: `sudo apt install fuse3`; Fedora: `sudo dnf install fuse3`), or start it without FUSE (it then unpacks to `/tmp` at each start):

```sh
./pi-pocket-desktop-x86_64.AppImage --appimage-extract-and-run
```

The AppImage adds no menu entry and no icon to your desktop. Keep the file where you want it (for example `~/Applications/`) and start it from there, or use a tool such as AppImageLauncher or Gear Lever to add a menu entry.

The server inside the AppImage is read-only. A newer Pi Pocket Desktop brings a newer server, and the app can update the AppImage itself: see [Updates](#updates).

### Debian and Ubuntu (.deb)

```sh
sha256sum --ignore-missing -c SHA256SUMS
sudo apt install ./pi-pocket-desktop_0.1.0-alpha.15_amd64.deb
pi-pocket-desktop
```

`apt` installs the libraries that the package needs. The app goes to `/opt/pi-pocket-desktop/`, with a link in `/usr/bin` and an entry in the application menu. The package is not signed and comes from no repository, so `apt` does not update it. The app tells you when a newer version is out and saves the checked package for you: see [Updates](#updates). The server in `/opt` belongs to root; a newer package brings a newer server.

### tar.gz and install.sh

```sh
sha256sum --ignore-missing -c SHA256SUMS
tar -xzf pi-pocket-desktop-linux-x86_64.tar.gz
cd pi-pocket-desktop-linux-x86_64
./install.sh
pi-pocket-desktop
```

`install.sh` needs no root access. It puts the app in `~/.local/bin`, Node.js and the server in `~/.local/share/pi-pocket-desktop/`, and an icon and a menu entry in `~/.local/share/`. `./install.sh --help` lists its options.

To replace an older managed Node.js on Linux x86_64, quit the app and run `./install.sh` from the new, verified archive. Do not use `--skip-node`. Use `./install.sh --skip-server` to keep the managed server unchanged. Copying only the desktop binary does not update an existing Node.js runtime. The installer does not update system Node.js.

## macOS

macOS 13.5 or newer, on Apple silicon (M1 or newer). Download `pi-pocket-desktop-macos-arm64.dmg`. There is no package for Intel Macs; the last one is in `v0.1.0-alpha.2`.

```sh
grep ' pi-pocket-desktop-macos-arm64.dmg$' SHA256SUMS | shasum -a 256 -c
```

1. Open the `.dmg` file.
2. Drag **Pi Pocket Desktop** to the **Applications** folder.
3. Eject the disk image, then start **Pi Pocket Desktop** from Applications.

Node.js and the Pi Pocket server are inside the app, in `Pi Pocket Desktop.app/Contents/Resources`. The licences are in the same folder: `LICENSE`, `THIRD-PARTY-NOTICES`, and `node/LICENSE`.

<!-- PKG-MACOS: the owner checks these words on a Mac before the release -->
The app is not notarized by Apple. It has only an ad-hoc signature, so macOS blocks the first start. On macOS 15 the title of the message is "“Pi Pocket Desktop” Not Opened", and the text is "Apple could not verify “Pi Pocket Desktop” is free of malware that may harm your Mac or compromise your privacy." If you trust the download:

1. Click **Done**.
2. Open **System Settings** > **Privacy & Security**.
3. Scroll down to **Security**. Next to "“Pi Pocket Desktop” was blocked to protect your Mac.", click **Open Anyway**.
4. In the next message, click **Open Anyway**, then enter your password or use Touch ID.

macOS keeps this choice: the next starts do not ask again. On macOS 13 and 14, you can also Control-click the app in Applications, select **Open**, then select **Open** in the message.

To skip these steps, remove the quarantine flag in Terminal after you copy the app:

```sh
xattr -dr com.apple.quarantine "/Applications/Pi Pocket Desktop.app"
```

If macOS says that the app "is damaged and can't be opened", the file changed after the build. Download it again and compare its hash with `SHA256SUMS`.

### Remote servers and remembered connections

When you connect to a server through **Connect to Pi Pocket Server** (for example, a Pi Pocket server reached over Tailscale), Pi Pocket Desktop remembers that server and reconnects to it on the next start instead of starting a local server on this computer.

- **Where it is kept:** `~/.config/pi-pocket-rune/connection.json` (or `$XDG_CONFIG_HOME/pi-pocket-rune/connection.json`) on Linux and macOS, written atomically with owner-only permissions (`0600`), and `%APPDATA%\pi-pocket-rune\connection.json` on Windows. Access keys are never written to `prefs.json` or logs.
- **Startup order:** an explicit `--url` flag or `PI_POCKET_URL` (with optional `PI_POCKET_TOKEN`) always wins and does not overwrite `connection.json`. Otherwise, if `connection.json` exists, the app checks that server first with a short timeout and connects directly when it answers.
- **When the remembered server is unavailable:** if it cannot be reached or times out, the app falls back to discovering or starting this computer's local server, keeps `connection.json` for later restarts, shows a notice naming the saved address, and prefills that address in the Connect dialog. If the server refuses the saved access key (HTTP 401 or 403), `connection.json` is cleared before falling back, while the address is still prefilled so you only need to enter the new key.
- **Forgetting or replacing it:** **Sign out** clears `connection.json`, **Forget server** in the Connect dialog clears it, and connecting to another server replaces it.

## Updates on macOS

<!-- UPD-MACOS: the owner checks on a Mac that no "Not Opened" message comes after an update -->
When a newer Pi Pocket Desktop is out, the **Update Pi Pocket** screen shows it. **Update and restart** downloads the disk image from GitHub, checks its SHA-256 against `SHA256SUMS`, checks the signature, the bundle id and the version of the new app, replaces the app in its folder, and starts the new version. The old version stays as `.Pi Pocket Desktop.app.old` (hidden, beside the app) until the new version has started once. macOS does not show the "Not Opened" message again for an update that the app installed itself.

The app cannot replace itself, and the **Update Pi Pocket** screen tells you to install the new version by hand, when:

- the app runs from the disk image, or from a temporary place that macOS made for it (open the app from the Applications folder, not from the downloaded disk image);
- your user cannot change the folder of the app (for example a standard user and `/Applications`);
- macOS does not let the app change itself. To allow it, open **System Settings** > **Privacy & Security** > **App Management** and turn on **Pi Pocket Desktop**.

The build has only an ad-hoc signature, so macOS sees each version as a new app. After an update, macOS can ask again for access to folders such as Desktop or Documents.

If the new version does not start, the app puts the old one back itself and writes a line to `~/Library/Caches/pi-pocket-desktop/updates/macos-restart.log`. If the new version starts but does not work, put the old one back in Terminal:

```sh
rm -rf "/Applications/Pi Pocket Desktop.app"
mv "/Applications/.Pi Pocket Desktop.app.old" "/Applications/Pi Pocket Desktop.app"
```

The `.tar.gz` archive does not update itself: download the newer archive.

### macOS archive

The `.tar.gz` archive holds the same files without the app bundle:

```sh
grep ' pi-pocket-desktop-macos-arm64.tar.gz$' SHA256SUMS | shasum -a 256 -c
tar -xzf pi-pocket-desktop-macos-arm64.tar.gz
cd pi-pocket-desktop-macos-arm64
xattr -dr com.apple.quarantine .
./pi-pocket-desktop
```

The app runs from the folder, next to its `node/` and `server/` folders. It runs from Terminal and shows no macOS notifications.

## Windows x64

Windows 10 version 1809 or later, or Windows 11. Two files hold the same app: the installer `pi-pocket-desktop-windows-x64-setup.exe`, and `pi-pocket-desktop-windows-x64.zip` to run the app from a folder.

### Installer

In PowerShell, in the folder of the download:

```powershell
Get-FileHash pi-pocket-desktop-windows-x64-setup.exe -Algorithm SHA256   # compare with the line in SHA256SUMS
Unblock-File pi-pocket-desktop-windows-x64-setup.exe
.\pi-pocket-desktop-windows-x64-setup.exe
```

Setup needs no administrator rights. It puts the app, Node.js and the server in `%LOCALAPPDATA%\Programs\Pi Pocket Desktop`, adds **Pi Pocket Desktop** to the Start menu and to **Settings → Apps → Installed apps**, and can add a desktop shortcut. Its last page has a **Launch Pi Pocket Desktop** box. Pi Pocket Desktop and Pi Pocket's own Windows app can be installed side by side.

The installer and the app are not signed. `Unblock-File` removes the download mark; run it only if you trust the file. Without it, Windows can show these warnings:

- Microsoft Edge can show a warning like "… isn't commonly downloaded. Make sure you trust … before you open it." Open the menu of the download (**…**) and select **Keep**; if Edge asks again, select **Show more**, then **Keep anyway**.
- Microsoft Defender SmartScreen can show a warning like "Windows protected your PC", with an unknown publisher. Select **More info**, then **Run anyway**.
- Smart App Control (Windows 11, when it is on in **Windows Security → App & browser control**) can block an unsigned program: the installer, and also `pi-pocket-desktop.exe` from the zip. It shows no **Run anyway** button. Nobody has tried the zip with Smart App Control on yet. If it blocks the app, the only way is to turn Smart App Control off.

### Remote servers and remembered connections

When you connect to a server through **Connect to Pi Pocket Server** (for example, a Pi Pocket server reached over Tailscale), Pi Pocket Desktop remembers that server and reconnects to it on the next start instead of starting a local server on this computer.

- **Where it is kept:** `~/.config/pi-pocket-rune/connection.json` (or `$XDG_CONFIG_HOME/pi-pocket-rune/connection.json`) on Linux and macOS, written atomically with owner-only permissions (`0600`), and `%APPDATA%\pi-pocket-rune\connection.json` on Windows. Access keys are never written to `prefs.json` or logs.
- **Startup order:** an explicit `--url` flag or `PI_POCKET_URL` (with optional `PI_POCKET_TOKEN`) always wins and does not overwrite `connection.json`. Otherwise, if `connection.json` exists, the app checks that server first with a short timeout and connects directly when it answers.
- **When the remembered server is unavailable:** if it cannot be reached or times out, the app falls back to discovering or starting this computer's local server, keeps `connection.json` for later restarts, shows a notice naming the saved address, and prefills that address in the Connect dialog. If the server refuses the saved access key (HTTP 401 or 403), `connection.json` is cleared before falling back, while the address is still prefilled so you only need to enter the new key.
- **Forgetting or replacing it:** **Sign out** clears `connection.json`, **Forget server** in the Connect dialog clears it, and connecting to another server replaces it.

## Updates on Windows

An installed copy updates itself. When a newer release exists, **Update Pi Pocket → Pi Pocket Desktop** shows it; select **Update and restart**. The app downloads the new setup program from GitHub into `%LOCALAPPDATA%\pi-pocket-desktop\updates`, checks it against the release's `SHA256SUMS`, and closes. A helper then checks the file again, runs Setup silently over the installed copy, and starts the app again. Your settings, your shortcuts and your Pi Pocket data stay.

If the update fails, the app starts again and says why. "Nothing changed" means that the old version still runs. If the update stopped while it copied files, the message gives the path of the downloaded setup program: run it by hand to repair the install. The Setup log is `%LOCALAPPDATA%\pi-pocket-desktop\updates\update-setup.log`.

The update runs the setup program that the app downloaded itself, so SmartScreen does not ask. Smart App Control (Windows 11) can still block it: then the app says so, and the old version stays.

You can also update by hand: run the setup program of the newer version. It closes a running app first (it asks).

A zip copy does not update itself: **Update Pi Pocket** shows **Open download page**.

### Zip

```powershell
Get-FileHash pi-pocket-desktop-windows-x64.zip -Algorithm SHA256   # compare with the line in SHA256SUMS
Unblock-File pi-pocket-desktop-windows-x64.zip
Expand-Archive pi-pocket-desktop-windows-x64.zip -DestinationPath C:\PiPocketDesktop
C:\PiPocketDesktop\pi-pocket-desktop-windows-x64\pi-pocket-desktop.exe
```

The app runs from the folder, next to its `node` and `server` folders.

- **Extract to a short folder** such as `C:\PiPocketDesktop`. Some files of the bundled server have paths of up to 195 characters, so below a deep folder (for example `Downloads` with a long user name) Windows can refuse to extract them.
- **SmartScreen:** without `Unblock-File`, Microsoft Defender SmartScreen can show a warning like "Windows protected your PC" at the first start: select **More info**, then **Run anyway**.

### Known limits on Windows

- The folder picker shows no drive letters and no network (UNC) paths.
- The app writes no log file; see Logs below.

### Logs

The app opens no console window. Started from PowerShell or Command Prompt, it prints its log there. To keep the log in a file, start it as `pi-pocket-desktop.exe 2> "%TEMP%\pi-pocket-desktop.log"` in Command Prompt. The local Pi Pocket server writes its log to `%USERPROFILE%\.pi-pocket\launcher.log`.

## Remote servers and remembered connections

When you connect to a server through **Connect to Pi Pocket Server** (for example, a Pi Pocket server reached over Tailscale), Pi Pocket Desktop remembers that server and reconnects to it on the next start instead of starting a local server on this computer.

- **Where it is kept:** `~/.config/pi-pocket-rune/connection.json` (or `$XDG_CONFIG_HOME/pi-pocket-rune/connection.json`) on Linux and macOS, written atomically with owner-only permissions (`0600`), and `%APPDATA%\pi-pocket-rune\connection.json` on Windows. Access keys are never written to `prefs.json` or logs.
- **Startup order:** an explicit `--url` flag or `PI_POCKET_URL` (with optional `PI_POCKET_TOKEN`) always wins and does not overwrite `connection.json`. Otherwise, if `connection.json` exists, the app checks that server first with a short timeout and connects directly when it answers.
- **When the remembered server is unavailable:** if it cannot be reached or times out, the app falls back to discovering or starting this computer's local server, keeps `connection.json` for later restarts, shows a notice naming the saved address, and prefills that address in the Connect dialog. If the server refuses the saved access key (HTTP 401 or 403), `connection.json` is cleared before falling back, while the address is still prefilled so you only need to enter the new key.
- **Forgetting or replacing it:** **Sign out** clears `connection.json`, **Forget server** in the Connect dialog clears it, and connecting to another server replaces it.

## Updates

Open **Menu → Updates** at the top right of Home or a session. The **Pi Pocket Desktop** section shows your installed version and update status. The **Updates** button shows **New** when a newer version is available. Server owners also see a separate section for the connected server. Select **Close** or press **Esc** to return.

The app checks GitHub for a newer Pi Pocket Desktop 5 seconds after it starts, then every 6 hours, and when you select **Check now**. It sends no token and no data about you. If sessions are working, the app asks first. To turn the automatic check off, clear **Check for new versions automatically** there. Before anything changes, the app checks each download against the release's `SHA256SUMS`, and it accepts files only from GitHub. If a step fails, the installed app stays as it was. A newer Pi Pocket Desktop also brings a newer Pi Pocket server.

What **Update and restart** does depends on how you installed the app:

- **AppImage:** the app replaces the AppImage file in its folder and starts the new version. The old file stays as `<name>.old` beside it until the next start.
- **`.deb`:** the app saves the checked package in your Downloads folder and shows the command to install it (`sudo apt install …`), with a **Copy** button. It never asks for your password.
- **tar.gz and `install.sh`:** the app saves the checked archive in your Downloads folder and shows the command that unpacks it and runs its `install.sh`.
- **macOS app:** see [Updates on macOS](#updates-on-macos).
- **Windows installer:** see [Updates on Windows](#updates-on-windows).
- **A zip or archive folder that you run in place** (Linux, macOS or Windows): **Open download page** opens the releases page. Download the new version by hand.

The update files go to `~/.cache/pi-pocket-desktop/updates` on Linux, `~/Library/Caches/pi-pocket-desktop/updates` on macOS, and `%LOCALAPPDATA%\pi-pocket-desktop\updates` on Windows.

## Uninstall

- Linux AppImage: delete the `.AppImage` file.
- Linux `.deb`: `sudo apt remove pi-pocket-desktop`.
- Linux `install.sh`: delete `~/.local/bin/pi-pocket-desktop`, `~/.local/share/pi-pocket-desktop/`, `~/.local/share/icons/hicolor/scalable/apps/pi-pocket-desktop.svg`, and `~/.local/share/applications/pi-pocket-desktop.desktop`.
- macOS: drag `/Applications/Pi Pocket Desktop.app` to the Trash, or delete the extracted folder of the archive. In Terminal, also delete `"/Applications/.Pi Pocket Desktop.app.old"` and `"/Applications/.Pi Pocket Desktop.app.update"` if they exist (left by an update). If `~/.local/share/pi-pocket-desktop/` exists (a server update from the app), delete it too.
- Windows installer: **Settings → Apps → Installed apps → Pi Pocket Desktop → … → Uninstall**. It closes the app and its local server first. It then asks if it must also delete the app's preferences (`%APPDATA%\pi-pocket-rune`) and a Node.js or server that the app downloaded itself (`%USERPROFILE%\.local\share\pi-pocket-desktop`). The default answer is **No**.
- Windows zip: delete the extracted folder.
- Preferences and remembered server: the app keeps them in `~/.config/pi-pocket-rune/` (`prefs.json` and `connection.json`) on Linux and macOS, and in `%APPDATA%\pi-pocket-rune\` on Windows. Delete that `pi-pocket-rune` folder too.
- Your Pi Pocket data in `~/.pi-pocket` stays.
