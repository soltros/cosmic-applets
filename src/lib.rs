use std::process::Command;

pub fn tailscale_details() -> (String, Vec<String>) {
    let output = Command::new("tailscale").args(["status", "--json"]).output();
    let Ok(output) = output else { return ("Tailscale CLI not found".into(), Vec::new()) };
    if !output.status.success() { return (String::from_utf8_lossy(&output.stderr).trim().into(), Vec::new()); }
    let Ok(json) = serde_json::from_slice::<serde_json::Value>(&output.stdout) else {
        return ("Could not read Tailscale status".into(), Vec::new());
    };
    let backend = json["BackendState"].as_str().unwrap_or("Unknown");
    let self_node = &json["Self"];
    let local_ip = self_node["TailscaleIPs"].as_array().and_then(|ips| ips.first()).and_then(|ip| ip.as_str()).unwrap_or("No Tailscale IP");
    let summary = format!("{} · {backend} · {local_ip}", self_node["HostName"].as_str().unwrap_or("This device"));
    let mut devices = Vec::new();
    if let Some(peers) = json["Peer"].as_object() {
        let mut peers: Vec<_> = peers.values().collect();
        peers.sort_by_key(|peer| (!peer["Online"].as_bool().unwrap_or(false), peer["HostName"].as_str().unwrap_or("Device").to_lowercase()));
        for peer in peers {
            let hostname = peer["HostName"].as_str().unwrap_or("Device");
            let ip = peer["TailscaleIPs"].as_array().and_then(|ips| ips.first()).and_then(|ip| ip.as_str()).unwrap_or("");
            let online = if peer["Online"].as_bool().unwrap_or(false) { "● Online" } else { "○ Offline" };
            let exit_node = if peer["ExitNodeOption"].as_bool().unwrap_or(false) { " · exit node" } else { "" };
            devices.push(format!("{hostname}  ·  {ip}  ·  {online}{exit_node}"));
        }
    }
    (summary, devices)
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
            operator_ok: bool,
            exit_node: String,
            file_path: String,
            recipient: String,
            inhibit_pid: Option<u32>,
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
        }
        impl cosmic::Application for $app {
            type Executor = cosmic::executor::Default;
            type Flags = ();
            type Message = Message;
            const APP_ID: &'static str = $id;
            fn core(&self) -> &cosmic::Core { &self.core }
            fn core_mut(&mut self) -> &mut cosmic::Core { &mut self.core }
            fn init(core: cosmic::Core, _: ()) -> (Self, cosmic::Task<cosmic::Action<Message>>) {
                let (status, devices, operator_ok) = if $kind == "tailscale" {
                    let (status, devices) = soltros_cosmic_applets::tailscale_details();
                    (status, devices, soltros_cosmic_applets::tailscale_operator_matches_user())
                } else { (String::new(), Vec::new(), true) };
                (Self { core, popup: None, status, devices, operator_ok, exit_node: String::new(), file_path: String::new(), recipient: String::new(), inhibit_pid: None }, cosmic::Task::none())
            }
            fn on_close_requested(&self, id: cosmic::iced::window::Id) -> Option<Message> { Some(Message::PopupClosed(id)) }
            fn view(&self) -> cosmic::Element<'_, Message> {
                self.core.applet.icon_button($icon).on_press(Message::TogglePopup).into()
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
                    let connect: cosmic::Element<'_, Message> = widget::button::standard("Connect").on_press(Message::Connect(true)).into();
                    let disconnect: cosmic::Element<'_, Message> = widget::button::standard("Disconnect").on_press(Message::Connect(false)).into();
                    let connection = widget::settings::section()
                        .title("Connection")
                        .add(widget::settings::item("This device", widget::text(self.status.clone())))
                        .add(widget::settings::item("Actions", widget::row([connect, disconnect]).spacing(8)))
                        .add(widget::settings::item("", widget::button::text("Refresh status").on_press(Message::Refresh)));
                    content = content.push(connection);

                    let mut devices = widget::settings::section().title(format!("Tailnet devices · {}", self.devices.len()));
                    if self.devices.is_empty() {
                        devices = devices.add(widget::text("No peer devices found"));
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
                    Message::Refresh => { (self.status, self.devices) = soltros_cosmic_applets::tailscale_details(); self.operator_ok = soltros_cosmic_applets::tailscale_operator_matches_user(); },
                    Message::Connect(up) => { let _ = soltros_cosmic_applets::run(if up { &["tailscale", "up"] } else { &["tailscale", "down"] }); (self.status, self.devices) = soltros_cosmic_applets::tailscale_details(); self.operator_ok = soltros_cosmic_applets::tailscale_operator_matches_user(); },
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
