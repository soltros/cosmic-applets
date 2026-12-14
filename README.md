# COSMIC applets

Four native COSMIC panel applets built with libcosmic: Tailscale, Caffeine,
ChatGPT, and Gemini. The project follows the official
[COSMIC applet template](https://github.com/pop-os/cosmic-applet-template).

## Applets

- **Tailscale** reads `tailscale status --json`, displays this device and peers,
  toggles the connection, selects an exit node, and sends files with
  `tailscale file cp`.
- **Caffeine** holds a `systemd-inhibit` idle/sleep lock while enabled.
- **ChatGPT** and **Gemini** open their sites in an isolated browser app window
  (Chromium/Chrome app mode when available; otherwise the default browser).

The Tailscale daemon and CLI must be installed and authorized. `tailscale file
cp` follows Tailscale's normal file-drop behavior; the recipient must be online
and able to receive files. AI applets use the user's existing browser session;
they do not request API keys.

## Build

Requires the Rust toolchain and COSMIC/libcosmic build dependencies. Run
`cargo build --release --bins`. Each binary is a separate panel applet. Install
the binaries and corresponding desktop files with `./install.sh`, then add the
applets from COSMIC Settings → Desktop → Panel → Applets.

The libcosmic dependency tracks upstream because COSMIC's applet API is coupled
to the compositor release. Build against the same COSMIC generation as the
desktop where the applets will run.
