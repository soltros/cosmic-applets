pub mod icons;
use std::process::Command;
use serde::{Deserialize, Serialize};

const DRAWER_APP_ID: &str = "io.github.soltros.CosmicAppletDrawer";

#[derive(Debug, Clone)]
pub struct DrawerApplet {
    pub profile: String,
    pub area: String,
    pub id: String,
    pub name: String,
    pub visible: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct HiddenApplet {
    profile: String,
    area: String,
    index: usize,
    id: String,
}

fn drawer_state_path() -> std::path::PathBuf {
    std::env::var_os("XDG_DATA_HOME").map(std::path::PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|home| std::path::PathBuf::from(home).join(".local/share")))
        .unwrap_or_else(|| std::path::PathBuf::from(".local/share"))
        .join("cosmic-applets/drawer-hidden.json")
}

fn read_hidden() -> Vec<HiddenApplet> {
    std::fs::read(drawer_state_path()).ok()
        .and_then(|data| serde_json::from_slice(&data).ok()).unwrap_or_default()
}

fn write_hidden(hidden: &[HiddenApplet]) -> Result<(), String> {
    let path = drawer_state_path();
    let parent = path.parent().ok_or_else(|| "Invalid applet drawer state path".to_string())?;
    std::fs::create_dir_all(parent).map_err(|error| error.to_string())?;
    let data = serde_json::to_vec_pretty(hidden).map_err(|error| error.to_string())?;
    let temporary = path.with_extension("json.tmp");
    std::fs::write(&temporary, data).map_err(|error| error.to_string())?;
    std::fs::rename(temporary, path).map_err(|error| error.to_string())
}

fn panel_entries() -> Vec<String> {
    use cosmic::cosmic_config::ConfigGet;
    cosmic::cosmic_config::Config::new("com.system76.CosmicPanel", 1)
        .and_then(|config| config.get::<Vec<String>>("entries"))
        .unwrap_or_else(|_| vec!["Panel".into(), "Dock".into()])
}

fn applet_name(id: &str) -> String {
    let desktop_file = format!("{id}.desktop");
    let mut dirs = Vec::new();
    if let Some(path) = std::env::var_os("XDG_DATA_HOME") {
        dirs.push(std::path::PathBuf::from(path).join("applications"));
    } else if let Some(home) = std::env::var_os("HOME") {
        dirs.push(std::path::PathBuf::from(home).join(".local/share/applications"));
    }
    for path in std::env::var_os("XDG_DATA_DIRS").unwrap_or_else(|| "/usr/local/share:/usr/share".into()).to_string_lossy().split(':') {
        dirs.push(std::path::PathBuf::from(path).join("applications"));
    }
    for dir in dirs {
        let path = dir.join(&desktop_file);
        if let Ok(contents) = std::fs::read_to_string(path) {
            if let Some(name) = contents.lines().find_map(|line| line.strip_prefix("Name=")) {
                return name.to_owned();
            }
        }
    }
    id.rsplit('.').next().unwrap_or(id).to_owned()
}

pub fn drawer_applets() -> Vec<DrawerApplet> {
    use cosmic::cosmic_config::ConfigGet;
    let hidden = read_hidden();
    let mut items = Vec::new();
    for profile in panel_entries() {
        let Ok(config) = cosmic::cosmic_config::Config::new(&format!("com.system76.CosmicPanel.{profile}"), 1) else { continue };
        let center = config.get::<Option<Vec<String>>>("plugins_center").ok().flatten().unwrap_or_default();
        for id in center {
            if id != DRAWER_APP_ID {
                items.push(DrawerApplet { profile: profile.clone(), area: "center".into(), name: applet_name(&id), id, visible: true });
            }
        }
        if let Ok(Some((left, right))) = config.get::<Option<(Vec<String>, Vec<String>)>>("plugins_wings") {
            for (area, list) in [("left", left), ("right", right)] {
                for id in list {
                    if id != DRAWER_APP_ID {
                        items.push(DrawerApplet { profile: profile.clone(), area: area.into(), name: applet_name(&id), id, visible: true });
                    }
                }
            }
        }
    }
    for item in hidden {
        if !items.iter().any(|active| active.profile == item.profile && active.area == item.area && active.id == item.id) {
            items.push(DrawerApplet { profile: item.profile, area: item.area, name: applet_name(&item.id), id: item.id, visible: false });
        }
    }
    items.sort_by(|a, b| (&a.profile, &a.area, &a.name).cmp(&(&b.profile, &b.area, &b.name)));
    items
}

pub fn set_drawer_applet(profile: &str, area: &str, id: &str, visible: bool) -> Result<(), String> {
    use cosmic::cosmic_config::{ConfigGet, ConfigSet};
    let config = cosmic::cosmic_config::Config::new(&format!("com.system76.CosmicPanel.{profile}"), 1)
        .map_err(|error| error.to_string())?;
    let mut hidden = read_hidden();
    if area == "center" {
        let mut plugins = config.get::<Option<Vec<String>>>("plugins_center").map_err(|error| error.to_string())?.unwrap_or_default();
        if visible {
            if !plugins.iter().any(|plugin| plugin == id) {
                let saved = hidden.iter().position(|item| item.profile == profile && item.area == area && item.id == id)
                    .map(|index| hidden.remove(index));
                let index = saved.map(|item| item.index).unwrap_or(plugins.len()).min(plugins.len());
                plugins.insert(index, id.to_owned());
            }
        } else if let Some(index) = plugins.iter().position(|plugin| plugin == id) {
            plugins.remove(index);
            hidden.retain(|item| !(item.profile == profile && item.area == area && item.id == id));
            hidden.push(HiddenApplet { profile: profile.to_owned(), area: area.to_owned(), index, id: id.to_owned() });
        }
        config.set("plugins_center", Some(plugins)).map_err(|error| error.to_string())?;
    } else {
        let mut wings = config.get::<Option<(Vec<String>, Vec<String>)>>("plugins_wings")
            .map_err(|error| error.to_string())?.unwrap_or_default();
        let list = if area == "left" { &mut wings.0 } else if area == "right" { &mut wings.1 } else { return Err("Unknown panel area".into()); };
        if visible {
            if !list.iter().any(|plugin| plugin == id) {
                let saved = hidden.iter().position(|item| item.profile == profile && item.area == area && item.id == id)
                    .map(|index| hidden.remove(index));
                let index = saved.map(|item| item.index).unwrap_or(list.len()).min(list.len());
                list.insert(index, id.to_owned());
            }
        } else if let Some(index) = list.iter().position(|plugin| plugin == id) {
            list.remove(index);
            hidden.retain(|item| !(item.profile == profile && item.area == area && item.id == id));
            hidden.push(HiddenApplet { profile: profile.to_owned(), area: area.to_owned(), index, id: id.to_owned() });
        }
        config.set("plugins_wings", Some(wings)).map_err(|error| error.to_string())?;
    }
    write_hidden(&hidden)
}

pub fn tailscale_details() -> (String, Vec<String>, bool) {
    let output = Command::new("tailscale").args(["status", "--json"]).output();
    let Ok(output) = output else { return ("Tailscale CLI not found".into(), Vec::new(), false) };
    if !output.status.success() { return (String::from_utf8_lossy(&output.stderr).trim().into(), Vec::new(), false); }
    let Ok(json) = serde_json::from_slice::<serde_json::Value>(&output.stdout) else {
        return ("Could not read Tailscale status".into(), Vec::new(), false);
    };
    let backend = json["BackendState"].as_str().unwrap_or("Unknown");
    let connected = backend == "Running";
    let self_node = &json["Self"];
    let local_ip = self_node["TailscaleIPs"].as_array().and_then(|ips| ips.first()).and_then(|ip| ip.as_str()).unwrap_or("No Tailscale IP");
    let summary = format!("{} · {backend} · {local_ip}", self_node["HostName"].as_str().unwrap_or("This device"));
    let mut devices = Vec::new();
    if let Some(peers) = json["Peer"].as_object() {
        let mut peers: Vec<_> = peers.values().filter(|peer| peer["Online"].as_bool().unwrap_or(false)).collect();
        peers.sort_by_key(|peer| peer["HostName"].as_str().unwrap_or("Device").to_lowercase());
        for peer in peers {
            let hostname = peer["HostName"].as_str().unwrap_or("Device");
            let ip = peer["TailscaleIPs"].as_array().and_then(|ips| ips.first()).and_then(|ip| ip.as_str()).unwrap_or("");
            let online = if peer["Online"].as_bool().unwrap_or(false) { "● Online" } else { "○ Offline" };
            let exit_node = if peer["ExitNodeOption"].as_bool().unwrap_or(false) { " · exit node" } else { "" };
            devices.push(format!("{hostname}  ·  {ip}  ·  {online}{exit_node}"));
        }
    }
    (summary, devices, connected)
}

pub fn tailscale_operator_matches_user() -> bool {
    let username = std::env::var("USER").ok().filter(|name| !name.is_empty()).or_else(|| {
        Command::new("id").arg("-un").output().ok()
            .filter(|output| output.status.success())
            .map(|output| String::from_utf8_lossy(&output.stdout).trim().to_owned())
    });
    let Some(username) = username else { return false };
    let Ok(output) = Command::new("tailscale").args(["debug", "prefs"]).output() else { return false };
    if !output.status.success() { return false; }
    let Ok(prefs) = serde_json::from_slice::<serde_json::Value>(&output.stdout) else { return false; };
    prefs.get("OperatorUser").or_else(|| prefs.get("operator_user"))
        .and_then(serde_json::Value::as_str) == Some(username.as_str())
}

pub fn run(args: &[&str]) -> String {
    match Command::new(args[0]).args(&args[1..]).output() {
        Ok(out) if out.status.success() => String::from_utf8_lossy(&out.stdout).trim().to_string(),
        Ok(out) => String::from_utf8_lossy(&out.stderr).trim().to_string(),
        Err(e) => format!("Could not run {}: {e}", args[0]),
    }
}

pub fn open_ai_window(service: &str) {
    let script = std::env::current_exe().ok()
        .and_then(|path| path.parent().map(|dir| dir.join("../share/cosmic-applets/ai-webview.js")))
        .filter(|path| path.exists())
        .unwrap_or_else(|| std::path::PathBuf::from("data/ai-webview.js"));
    let _ = Command::new("gjs").arg(script).arg(service).spawn();
}

#[macro_export]
macro_rules! applet {
    ($app:ident, $id:literal, $kind:literal, $icon:literal) => {
        struct $app {
            core: cosmic::Core,
            popup: Option<cosmic::iced::window::Id>,
            status: String,
            devices: Vec<String>,
            connected: bool,
            operator_ok: bool,
            exit_node: String,
            file_path: String,
            recipient: String,
            inhibit_pid: Option<u32>,
            drawer_items: Vec<soltros_cosmic_applets::DrawerApplet>,
        }
        #[derive(Debug, Clone)]
        enum Message {
            TogglePopup,
            PopupClosed(cosmic::iced::window::Id),
            Refresh,
            Connect(bool),
            ExitNode(String),
            FilePath(String),
            Recipient(String),
            ApplyExit,
            SendFile,
            Caffeine,
            OpenUrl(&'static str),
            DrawerToggle { profile: String, area: String, id: String, visible: bool },
        }
        impl cosmic::Application for $app {
            type Executor = cosmic::executor::Default;
            type Flags = ();
            type Message = Message;
            const APP_ID: &'static str = $id;
            fn core(&self) -> &cosmic::Core { &self.core }
            fn core_mut(&mut self) -> &mut cosmic::Core { &mut self.core }
            fn init(core: cosmic::Core, _: ()) -> (Self, cosmic::Task<cosmic::Action<Message>>) {
                let (status, devices, connected, operator_ok) = if $kind == "tailscale" {
                    let (status, devices, connected) = soltros_cosmic_applets::tailscale_details();
                    (status, devices, connected, soltros_cosmic_applets::tailscale_operator_matches_user())
                } else { (String::new(), Vec::new(), false, true) };
                let drawer_items = if $kind == "drawer" { soltros_cosmic_applets::drawer_applets() } else { Vec::new() };
                (Self { core, popup: None, status, devices, connected, operator_ok, exit_node: String::new(), file_path: String::new(), recipient: String::new(), inhibit_pid: None, drawer_items }, cosmic::Task::none())
            }
            fn on_close_requested(&self, id: cosmic::iced::window::Id) -> Option<Message> { Some(Message::PopupClosed(id)) }
            fn view(&self) -> cosmic::Element<'_, Message> {
                self.core.applet.icon_button_from_handle($crate::icons::panel_icon($kind,$icon)).on_press(Message::TogglePopup).into()
            }
            fn view_window(&self, _: cosmic::iced::window::Id) -> cosmic::Element<'_, Message> {
                use cosmic::widget;
                let mut content = widget::column(std::iter::empty::<cosmic::Element<'_, Message>>()).spacing(8).padding(12);
                if $kind == "tailscale" {
                    if !self.operator_ok {
                        let username = std::env::var("USER").unwrap_or_else(|_| "your-user".into());
                        let warning = widget::settings::section()
                            .title("Setup required")
                            .add(widget::text(format!("This applet may not be able to control Tailscale because the operator is not set to {username}. Run: sudo tailscale set --operator=$USER")));
                        content = content.push(warning);
                    }
                    let connection = widget::settings::section()
                        .title("Connection")
                        .add(widget::settings::item("This device", widget::text(self.status.clone())))
                        .add(widget::settings::item("Actions", widget::button::suggested(if self.connected { "Disconnect" } else { "Connect" }).on_press(Message::Connect(!self.connected))))
                        .add(widget::settings::item("", widget::button::text("Refresh status").on_press(Message::Refresh)));
                    content = content.push(connection);

                    let mut devices = widget::settings::section().title(format!("Online devices · {}", self.devices.len()));
                    if self.devices.is_empty() {
                        devices = devices.add(widget::text("No devices are online"));
                    } else {
                        for device in &self.devices {
                            devices = devices.add(widget::text(device.clone()));
                        }
                    }
                    content = content.push(devices);

                    let exit_node = widget::settings::section()
                        .title("Exit node")
                        .add(widget::text_input("Hostname or Tailscale IP", &self.exit_node).on_input(Message::ExitNode))
                        .add(widget::button::suggested("Apply exit node").on_press(Message::ApplyExit));
                    content = content.push(exit_node);

                    let send_file = widget::settings::section()
                        .title("Send a file")
                        .add(widget::text_input("File path", &self.file_path).on_input(Message::FilePath))
                        .add(widget::text_input("Recipient device", &self.recipient).on_input(Message::Recipient))
                        .add(widget::button::suggested("Send file").on_press(Message::SendFile));
                    content = content.push(send_file);
                } else if $kind == "caffeine" {
                    content = content.push(widget::text(if self.inhibit_pid.is_some() { "Preventing idle and sleep" } else { "Allow normal idle and sleep behavior" }));
                    content = content.push(widget::button::suggested(if self.inhibit_pid.is_some() { "Turn off Caffeine" } else { "Keep awake" }).on_press(Message::Caffeine));
                } else if $kind == "drawer" {
                    let mut section = widget::settings::section().title("Panel and dock applets");
                    if self.drawer_items.is_empty() {
                        section = section.add(widget::text("No applets found in the active panel or dock."));
                    } else {
                        for item in &self.drawer_items {
                            let profile = item.profile.clone();
                            let area = item.area.clone();
                            let id = item.id.clone();
                            let label = format!("{} · {} {}", item.name, item.profile, item.area);
                            let toggle = widget::toggler(item.visible).on_toggle(move |visible| Message::DrawerToggle { profile: profile.clone(), area: area.clone(), id: id.clone(), visible });
                            section = section.add(widget::settings::item(label, toggle));
                        }
                    }
                    content = content.push(section);
                    if !self.status.is_empty() { content = content.push(widget::text(self.status.clone())); }
                } else {
                    content = content.push(widget::text("Chat with the service in its own WebKit window."));
                    content = content.push(widget::button::suggested("Open chat").on_press(Message::OpenUrl($kind)));
                }
                if !self.status.is_empty() && $kind != "tailscale" { content = content.push(widget::text(self.status.clone())); }
                if $kind == "tailscale" {
                    self.core.applet.popup_container(widget::scrollable(content)).into()
                } else {
                    self.core.applet.popup_container(content).into()
                }
            }
            fn update(&mut self, message: Message) -> cosmic::Task<cosmic::Action<Message>> {
                match message {
                    Message::TogglePopup => return if let Some(id) = self.popup.take() { cosmic::iced::platform_specific::shell::wayland::commands::popup::destroy_popup(id) } else {
                        let id = cosmic::iced::window::Id::unique(); self.popup = Some(id);
                        cosmic::iced::platform_specific::shell::wayland::commands::popup::get_popup(self.core.applet.get_popup_settings(self.core.main_window_id().unwrap(), id, None, None, None))
                    },
                    Message::PopupClosed(id) => if self.popup == Some(id) { self.popup = None; },
                    Message::Refresh => { (self.status, self.devices, self.connected) = soltros_cosmic_applets::tailscale_details(); self.operator_ok = soltros_cosmic_applets::tailscale_operator_matches_user(); },
                    Message::Connect(up) => { let _ = soltros_cosmic_applets::run(if up { &["tailscale", "up"] } else { &["tailscale", "down"] }); (self.status, self.devices, self.connected) = soltros_cosmic_applets::tailscale_details(); self.operator_ok = soltros_cosmic_applets::tailscale_operator_matches_user(); },
                    Message::ExitNode(node) => self.exit_node = node,
                    Message::FilePath(path) => self.file_path = path,
                    Message::Recipient(name) => self.recipient = name,
                    Message::ApplyExit => { let result = if self.exit_node.trim().is_empty() { soltros_cosmic_applets::run(&["tailscale", "set", "--exit-node="]) } else { let arg = format!("--exit-node={}", self.exit_node.trim()); soltros_cosmic_applets::run(&["tailscale", "set", &arg]) }; if !result.is_empty() { self.status = result; } },
                    Message::SendFile => { if !self.file_path.trim().is_empty() && !self.recipient.trim().is_empty() { let target = format!("{}:", self.recipient.trim()); self.status = soltros_cosmic_applets::run(&["tailscale", "file", "cp", self.file_path.trim(), &target]); } else { self.status = "Enter a file path and recipient device".into(); } },
                    Message::Caffeine => if let Some(pid) = self.inhibit_pid.take() { let _ = std::process::Command::new("kill").arg(pid.to_string()).status(); } else {
                        self.inhibit_pid = std::process::Command::new("systemd-inhibit").args(["--what=idle:sleep", "--mode=block", "--why=Caffeine applet", "sleep", "infinity"]).spawn().ok().map(|child| child.id());
                        if self.inhibit_pid.is_none() { self.status = "Could not start systemd-inhibit".into(); }
                    },
                    Message::OpenUrl(service) => soltros_cosmic_applets::open_ai_window(service),
                    Message::DrawerToggle { profile, area, id, visible } => {
                        match soltros_cosmic_applets::set_drawer_applet(&profile, &area, &id, visible) {
                            Ok(()) => { self.drawer_items = soltros_cosmic_applets::drawer_applets(); self.status.clear(); }
                            Err(error) => self.status = format!("Could not update panel layout: {error}"),
                        }
                    }
                }
                cosmic::Task::none()
            }
            fn style(&self) -> Option<cosmic::iced::theme::Style> { Some(cosmic::applet::style()) }
        }
        impl Drop for $app {
            fn drop(&mut self) {
                if let Some(pid) = self.inhibit_pid.take() {
                    let _ = std::process::Command::new("kill").arg(pid.to_string()).status();
                }
            }
        }
        fn main() -> cosmic::iced::Result { cosmic::applet::run::<$app>(()) }
    };
}
