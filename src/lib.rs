use std::process::Command;

pub fn tailscale_status() -> String {
    let output = Command::new("tailscale").args(["status", "--json"]).output();
    let Ok(output) = output else { return "Tailscale CLI not found".into() };
    if !output.status.success() { return String::from_utf8_lossy(&output.stderr).trim().into(); }
    let Ok(json) = serde_json::from_slice::<serde_json::Value>(&output.stdout) else {
        return "Could not read Tailscale status".into();
    };
    let backend = json["BackendState"].as_str().unwrap_or("Unknown");
    let self_node = &json["Self"];
    let mut lines = vec![format!("{} · {backend}", self_node["HostName"].as_str().unwrap_or("This device"))];
    if let Some(peers) = json["Peer"].as_object() {
        lines.push(format!("{} devices in your tailnet", peers.len()));
        for peer in peers.values().take(12) {
            let hostname = peer["HostName"].as_str().unwrap_or("Device");
            let ip = peer["TailscaleIPs"].as_array().and_then(|ips| ips.first()).and_then(|ip| ip.as_str()).unwrap_or("");
            let online = if peer["Online"].as_bool().unwrap_or(false) { "● online" } else { "○ offline" };
            let exit_node = if peer["ExitNodeOption"].as_bool().unwrap_or(false) { " · exit node" } else { "" };
            lines.push(format!("{hostname}  {ip}  {online}{exit_node}"));
        }
    }
    lines.join("\n")
}

pub fn run(args: &[&str]) -> String {
    match Command::new(args[0]).args(&args[1..]).output() {
        Ok(out) if out.status.success() => String::from_utf8_lossy(&out.stdout).trim().to_string(),
        Ok(out) => String::from_utf8_lossy(&out.stderr).trim().to_string(),
        Err(e) => format!("Could not run {}: {e}", args[0]),
    }
}

pub fn open_app(url: &str) {
    for browser in ["chromium", "chromium-browser", "google-chrome", "google-chrome-stable"] {
        if Command::new(browser).arg(format!("--app={url}")).spawn().is_ok() { return; }
    }
    if Command::new("firefox").args(["--new-window", url]).spawn().is_ok() { return; }
    let _ = Command::new("xdg-open").arg(url).spawn();
}

#[macro_export]
macro_rules! applet {
    ($app:ident, $id:literal, $kind:literal, $icon:literal) => {
        struct $app {
            core: cosmic::Core,
            popup: Option<cosmic::iced::window::Id>,
            status: String,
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
                let status = if $kind == "tailscale" { soltros_cosmic_applets::tailscale_status() } else { String::new() };
                (Self { core, popup: None, status, exit_node: String::new(), file_path: String::new(), recipient: String::new(), inhibit_pid: None }, cosmic::Task::none())
            }
            fn on_close_requested(&self, id: cosmic::iced::window::Id) -> Option<Message> { Some(Message::PopupClosed(id)) }
            fn view(&self) -> cosmic::Element<'_, Message> {
                self.core.applet.icon_button($icon).on_press(Message::TogglePopup).into()
            }
            fn view_window(&self, _: cosmic::iced::window::Id) -> cosmic::Element<'_, Message> {
                use cosmic::widget;
                let mut content = widget::column(std::iter::empty::<cosmic::Element<'_, Message>>()).spacing(8).padding(12);
                if $kind == "tailscale" {
                    content = content.push(widget::text(self.status.clone()));
                    content = content.push(widget::button::standard("Refresh status").on_press(Message::Refresh));
                    let connect: cosmic::Element<'_, Message> = widget::button::standard("Connect").on_press(Message::Connect(true)).into();
                    let disconnect: cosmic::Element<'_, Message> = widget::button::standard("Disconnect").on_press(Message::Connect(false)).into();
                    content = content.push(widget::row([connect, disconnect]).spacing(8));
                    content = content.push(widget::text_input("Exit node hostname", &self.exit_node).on_input(Message::ExitNode));
                    content = content.push(widget::button::suggested("Use exit node").on_press(Message::ApplyExit));
                    content = content.push(widget::text_input("File to send (full path)", &self.file_path).on_input(Message::FilePath));
                    content = content.push(widget::text_input("Recipient device", &self.recipient).on_input(Message::Recipient));
                    content = content.push(widget::button::suggested("Send file").on_press(Message::SendFile));
                } else if $kind == "caffeine" {
                    content = content.push(widget::text(if self.inhibit_pid.is_some() { "Preventing idle and sleep" } else { "Allow normal idle and sleep behavior" }));
                    content = content.push(widget::button::suggested(if self.inhibit_pid.is_some() { "Turn off Caffeine" } else { "Keep awake" }).on_press(Message::Caffeine));
                } else {
                    let url = if $kind == "chatgpt" { "https://chatgpt.com/" } else { "https://gemini.google.com/" };
                    content = content.push(widget::text("Open in a dedicated browser app window."));
                    content = content.push(widget::button::suggested("Open window").on_press(Message::OpenUrl(url)));
                }
                if !self.status.is_empty() && $kind != "tailscale" { content = content.push(widget::text(self.status.clone())); }
                self.core.applet.popup_container(content).into()
            }
            fn update(&mut self, message: Message) -> cosmic::Task<cosmic::Action<Message>> {
                match message {
                    Message::TogglePopup => return if let Some(id) = self.popup.take() { cosmic::iced::platform_specific::shell::wayland::commands::popup::destroy_popup(id) } else {
                        let id = cosmic::iced::window::Id::unique(); self.popup = Some(id);
                        cosmic::iced::platform_specific::shell::wayland::commands::popup::get_popup(self.core.applet.get_popup_settings(self.core.main_window_id().unwrap(), id, None, None, None))
                    },
                    Message::PopupClosed(id) => if self.popup == Some(id) { self.popup = None; },
                    Message::Refresh => self.status = soltros_cosmic_applets::tailscale_status(),
                    Message::Connect(up) => { self.status = soltros_cosmic_applets::run(if up { &["tailscale", "up"] } else { &["tailscale", "down"] }); },
                    Message::ExitNode(node) => self.exit_node = node,
                    Message::FilePath(path) => self.file_path = path,
                    Message::Recipient(name) => self.recipient = name,
                    Message::ApplyExit => { self.status = if self.exit_node.trim().is_empty() { soltros_cosmic_applets::run(&["tailscale", "set", "--exit-node="]) } else { let arg = format!("--exit-node={}", self.exit_node.trim()); soltros_cosmic_applets::run(&["tailscale", "set", &arg]) }; },
                    Message::SendFile => { if !self.file_path.trim().is_empty() && !self.recipient.trim().is_empty() { let target = format!("{}:", self.recipient.trim()); self.status = soltros_cosmic_applets::run(&["tailscale", "file", "cp", self.file_path.trim(), &target]); } else { self.status = "Enter a file path and recipient device".into(); } },
                    Message::Caffeine => if let Some(pid) = self.inhibit_pid.take() { let _ = std::process::Command::new("kill").arg(pid.to_string()).status(); } else {
                        self.inhibit_pid = std::process::Command::new("systemd-inhibit").args(["--what=idle:sleep", "--mode=block", "--why=Caffeine applet", "sleep", "infinity"]).spawn().ok().map(|child| child.id());
                        if self.inhibit_pid.is_none() { self.status = "Could not start systemd-inhibit".into(); }
                    },
                    Message::OpenUrl(url) => soltros_cosmic_applets::open_app(url),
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
