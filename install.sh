#!/usr/bin/env bash
set -euo pipefail

cd "$(dirname "$(readlink -f "$0")")"

if [[ ! -f /etc/arch-release ]]; then
  echo "This installer targets Arch Linux (including Arch-based COSMIC installs)." >&2
  exit 1
fi

if ! command -v pacman >/dev/null; then
  echo "pacman was not found; this installer requires Arch Linux." >&2
  exit 1
fi

if ! command -v cargo >/dev/null || ! command -v gjs >/dev/null || ! pkg-config --exists wayland-client xkbcommon webkitgtk-6.0 2>/dev/null; then
  echo "Installing Rust and COSMIC build dependencies with pacman..."
  sudo pacman -S --needed --noconfirm base-devel rust cargo pkgconf wayland libxkbcommon \
    libinput libxkbcommon-x11 fontconfig freetype2 mesa libglvnd systemd webkitgtk-6.0 gjs
fi

echo "Building COSMIC applets (first build can take several minutes)..."
cargo build --release --bins

data_home="${XDG_DATA_HOME:-$HOME/.local/share}"
bin_dir="$HOME/.local/bin"
app_dir="$data_home/applications"
install -d "$bin_dir" "$app_dir"

for name in tailscale caffeine chatgpt gemini drawer launch-hub; do
  install -m 755 "target/release/cosmic-applet-$name" "$bin_dir/cosmic-applet-$name"
done
install -d "$data_home/cosmic-applets"
install -m 644 data/ai-webview.js "$data_home/cosmic-applets/ai-webview.js"

write_desktop() {
  local name="$1" title="$2" icon="$3" id="$4"
  cat > "$app_dir/$id.desktop" <<EOF
[Desktop Entry]
Type=Application
Name=$title
Comment=$title COSMIC panel applet
Exec=$bin_dir/cosmic-applet-$name
Icon=$icon
Terminal=false
NoDisplay=true
X-CosmicApplet=true
${5:-X-CosmicHoverPopup=Auto}
X-OverflowPriority=10
EOF
}

write_desktop tailscale "Tailscale" network-vpn-symbolic io.github.soltros.CosmicTailscale
write_desktop caffeine "Caffeine" display-brightness-symbolic io.github.soltros.CosmicCaffeine
write_desktop chatgpt "ChatGPT" user-available-symbolic io.github.soltros.CosmicChatGPT
write_desktop gemini "Gemini" user-available-symbolic io.github.soltros.CosmicGemini
write_desktop drawer "Applet Drawer" view-grid-symbolic io.github.soltros.CosmicAppletDrawer
write_desktop launch-hub "Launch Hub" view-app-grid-symbolic io.github.soltros.CosmicLaunchHub X-HostWaylandDisplay=true

gjs_bin="$(command -v gjs)"
write_web_desktop() {
  local name="$1" title="$2" icon="$3" id="$4"
  cat > "$app_dir/$id.desktop" <<EOF
[Desktop Entry]
Type=Application
Name=$title
Comment=$title embedded WebKit application
Exec=$gjs_bin "$data_home/cosmic-applets/ai-webview.js" $name
Icon=$icon
StartupWMClass=$id
Terminal=false
Categories=Network;WebBrowser;
EOF
}

write_web_desktop chatgpt "ChatGPT" internet-web-browser io.github.soltros.CosmicChatGPT.Web
write_web_desktop gemini "Gemini" gemini io.github.soltros.CosmicGemini.Web

if command -v update-desktop-database >/dev/null; then
  update-desktop-database "$app_dir" || true
fi

echo "Installed to $bin_dir and $app_dir. Open COSMIC Settings → Desktop → Panel → Applets and add the applets you want."
echo "If the applets do not appear yet, log out and back in, then check the Applets list again."
