# COSMIC applets

Seventeen COSMIC panel applets built with libcosmic. The project follows the official
[COSMIC applet template](https://github.com/pop-os/cosmic-applet-template).

The applets prefer full-color Papirus icons when installed and fall back to the desktop theme. On Arch, the optional package is `papirus-icon-theme`. Rerun `./install.sh` after adding Papirus to refresh the Settings icons.

## Smart Tray

Run `./install.sh` on Arch and open **COSMIC Settings → Desktop → Panel → Applets**.
Add **Smart Tray**, then remove the stock **Notifications Tray** (Status Area)
from the panel to avoid duplicate icons. Keep the system package installed
because it provides COSMIC’s StatusNotifierWatcher service. To switch back,
restore the stock applet and remove Smart Tray.

Click the tray icon to see hidden icons. Left-click activates an application or
opens its menu. Right-click opens its exported menu. Under **Configure tray**,
click a running application's mode to cycle through the following choices.

| Mode | Normal | Requests attention |
| --- | --- | --- |
| Auto (default) | Drawer | Panel |
| Panel | Panel | Panel |
| Drawer | Drawer | Drawer |
| Disabled | Hidden | Hidden |

In **Configure tray**, drag a name onto another name to insert it before
that item. Dragging between groups adopts the destination’s current placement.
Drop onto **Panel**, **Drawer**, **Auto** or **Disabled** to set a rule directly.
The ↑ button moves an item earlier within its group.

Choose **Applets** from the tray to hide and restore panel or dock widgets.
This shares saved positions with the standalone Applet Drawer. Smart Tray
excludes itself from this list so you can always reach the controls.

Icons spill into the
drawer when panel space is limited. Rules and order are stored in
`$XDG_CONFIG_HOME/cosmic-applets/tray.json` (normally under `~/.config`).
Rules use the application's StatusNotifierItem ID, falling back to its title
or registration name. Apps without stable identifiers may lose their rules.
Smart Tray handles application indicators. Applet Drawer manages panel widgets.

Smart Tray adapts [System76’s Status Area](https://github.com/pop-os/cosmic-applets/tree/c5c3a7ed2cec86305a22fae02832de4b9994ae3d/cosmic-applet-status-area)
with a persistent drawer, visibility rules, ordering and attention handling.
Its source is distributed under [GPL-3.0-only](smart-tray/LICENSE).

## Window Tray

Click an idle pin to launch its app or a running app to focus its window.
When several windows share a button, click it to choose a window by title
and workspace. In icon mode, the number beside the icon shows the window count.

Open **+** and choose **Group** beside a pin to add another running or installed
app to it. Choose **Separate** to undo that choice. Apps with their own pins
stay independent. **Ungroup windows** temporarily gives every window its own
button. **Group by app** restores your groups. These choices are saved in
`~/.config/cosmic-applets/window-groups.json` or the equivalent XDG directory.

## Desktop tools

Add each tool independently. The shared Rust popup runs an embedded Python 3
helper for desktop commands. Window Switcher uses COSMIC’s Wayland protocols
directly. Install optional utilities for the tools you use.

| Applet | What it does | Tools |
| --- | --- | --- |
| Quick Settings | Adjust sound and laptop brightness, switch Wi-Fi and Bluetooth, open power and other settings | wpctl, brightnessctl, nmcli, bluetoothctl, cosmic-settings |
| Places | Open home folders, GTK bookmarks and recent files | gio, a compatible file manager |
| Window Switcher | Search window titles and applications by workspace and focus a result | COSMIC compositor |
| Clipboard Manager | Search history, copy text or images and pin text | cliphist, wl-clipboard |
| Arch Updates | Check repository and AUR updates and open an interactive upgrade in a terminal | pacman-contrib, yay or paru, cosmic-term |
| System Monitor | Show live CPU and RAM every three seconds on horizontal panels, CPU on vertical panels. Click for network and supported GPU readings | Linux procfs, optional nvidia-smi and cosmic-monitor |
| Audio Mixer | Set per-stream volume, mute and select default inputs and outputs | pactl and PulseAudio or PipeWire Pulse |
| Quick Commands | Run named programs, scripts and terminal commands | cosmic-edit for editing |
| Device Center | Browse GIO mounts and network shares, unmount volumes and mount removable disks | gio, GVfs, lsblk, udisksctl |
| Workspace Profiles | Start a group of applications together on the current workspace | cosmic-edit for editing |

### Commands and profiles

Open each applet once to create `commands.json` or `profiles.json` in
`~/.config/cosmic-applets` or the equivalent XDG configuration directory.
Click **Edit**, save the file, then click **Refresh**. Commands are argument
arrays, with no shell expansion. A profile is a list of those arrays.
Profiles launch applications without rearranging existing windows.

```json
{"SSH to lab": ["cosmic-term", "-e", "ssh", "lab"]}
```

```json
{"Writing": [["cosmic-edit"], ["cosmic-files"]]}
```

### Clipboard privacy

The installer does not start a clipboard recorder. If you already use cliphist,
the applet reads its database when opened. To opt in, run these as separate
session startup commands. They save clipboard contents to disk, which may
include secrets. Pinned text stays under `cosmic-applets/pins` in your config
directory until unpinned, even if you clear cliphist.

```sh
wl-paste --type text --watch cliphist store
wl-paste --type image --watch cliphist store
```

## Other applets

- **Launch Hub** combines an Applications icon and search bar in one panel applet.
  Click the icon to browse an alphabetical grid. Scroll or use the page controls,
  or select Places to browse folders. To toggle the grid from a keyboard shortcut,
  bind `cosmic-applet-launch-hub --toggle-menu` while the applet is on the panel.
  Type in the panel to send your query to COSMIC Launcher
  after a short pause or press Enter to send it immediately. Continue typing in Launcher.
  Click the magnifying glass to open Launcher directly.
  On vertical panels the search bar becomes a magnifying glass.
  Add it to the panel, then remove the separate App Library and Launcher buttons.
- **Tailscale** reads `tailscale status --json`, displays this device and peers,
  toggles the connection, selects an exit node, and sends files with
  `tailscale file cp`.
- **Caffeine** holds a `systemd-inhibit` idle/sleep lock while enabled.
- **Applet Drawer** hides and restores applets in the active COSMIC panel and
  dock, saving each applet's original position.
- **ChatGPT** and **Gemini** open app-owned GTK windows with embedded WebKitGTK
  views. They do not launch the default browser.

## Icon Browser

Icon Browser is a standalone COSMIC window for searching installed icon themes.
Select an icon to preview its file and theme, then copy its icon name. It searches
icons under the XDG icon directories, including COSMIC, Adwaita, Papirus, and
other installed themes. Launch it from the application launcher after installing.

The Tailscale daemon and CLI must be installed and authorized. `tailscale file
cp` follows Tailscale's normal file-drop behavior; the recipient must be online
and able to receive files. AI applets use an embedded WebKitGTK profile and do
not request API keys. Sign in from each app's window on first use.

## Build

Requires the Rust toolchain and COSMIC/libcosmic build dependencies. Run
`cargo build --workspace --release --bins --locked`. Ten tools share one binary and have individual desktop entries. Install
the binaries and corresponding desktop files with `./install.sh`, then add the
applets from COSMIC Settings → Desktop → Panel → Applets.

The libcosmic dependency tracks upstream because COSMIC's applet API is coupled
to the compositor release. Build against the same COSMIC generation as the
desktop where the applets will run.

## Tests

Run `cargo test --workspace --locked` and `python3 -B -m unittest discover tests`.
