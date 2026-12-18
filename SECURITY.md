# Security policy

Pi Pocket Desktop is an experimental alpha maintained by one person. Only the latest release and the `main` branch get fixes.

## Report a vulnerability privately

Use GitHub's private vulnerability reporting: open the [Security tab](https://github.com/TannerMidd/pi-pocket-desktop/security) and select **Report a vulnerability** ([direct link](https://github.com/TannerMidd/pi-pocket-desktop/security/advisories/new)). Do not open a public issue for a security problem.

Include the app version or commit, your OS, the steps to reproduce, and what an attacker can do. Remove real tokens and addresses from logs. There is no fixed response time and no bug bounty.

## Scope

In scope: the desktop app (`crates/`), the install and bundle scripts (`scripts/`), and the release workflow. Examples:

- The app sends the owner token to a server other than the one it should, or leaks it (logs, command line, files with loose permissions).
- The app runs or opens something that a server, a link, or a file name controls, without the person's consent.
- A release bundle or `install.sh` installs something other than the pinned Node.js and Pi Pocket server.

Out of scope:

- The Pi Pocket server and web app. Report those to [Pi Pocket](https://github.com/TannerMidd/pi-pocket/blob/main/SECURITY.md).
- What Pi itself can do. Anyone who can steer Pi can run commands as your user, by design.

## Trust model

The app trusts the Pi Pocket server that it connects to. On the same computer, it reads the owner token from `~/.pi-pocket/config.json` and sends it only to the server that your own running launcher names. Release builds are not signed yet; check downloads against `SHA256SUMS`.
