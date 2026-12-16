# COSMIC applets

Six native COSMIC panel applets built with libcosmic: Tailscale, Caffeine,
ChatGPT, Gemini, Applet Drawer, and Launch Hub. The project follows the official
[COSMIC applet template](https://github.com/pop-os/cosmic-applet-template).

## Applets

- **Launch Hub** opens Applications on left-click and Launcher on right-click.
  Add it to the panel, then remove the separate App Library and Launcher buttons.
- **Tailscale** reads `tailscale status --json`, displays this device and peers,
  toggles the connection, selects an exit node, and sends files with
  `tailscale file cp`.
- **Caffeine** holds a `systemd-inhibit` idle/sleep lock while enabled.
- **Applet Drawer** hides and restores applets in the active COSMIC panel and
  dock, saving each applet's original position.
- **ChatGPT** and **Gemini** open app-owned GTK windows with embedded WebKitGTK
  views. They do not launch the default browser.

The Tailscale daemon and CLI must be installed and authorized. `tailscale file
cp` follows Tailscale's normal file-drop behavior; the recipient must be online
and able to receive files. AI applets use an embedded WebKitGTK profile and do
not request API keys. Sign in from each app's window on first use.

## Build

Requires the Rust toolchain and COSMIC/libcosmic build dependencies. Run
`cargo build --release --bins`. Each binary is a separate panel applet. Install
the binaries and corresponding desktop files with `./install.sh`, then add the
applets from COSMIC Settings → Desktop → Panel → Applets.

The libcosmic dependency tracks upstream because COSMIC's applet API is coupled
to the compositor release. Build against the same COSMIC generation as the
desktop where the applets will run.
