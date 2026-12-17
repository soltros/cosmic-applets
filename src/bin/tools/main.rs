mod windows;
use cosmic::{
    Element,
    app::{Core, Task},
    iced::{
        Length,
        platform_specific::shell::wayland::commands::popup::{destroy_popup, get_popup},
        window,
    },
    widget::{self, button, text},
};
use std::{
    collections::HashSet,
    io::Write,
    path::PathBuf,
    process::{Command, Stdio},
};

#[derive(Debug, Clone, serde::Deserialize)]
struct Entry {
    label: String,
    #[serde(default)]
    actions: Vec<(String, Vec<String>)>,
}
type ResultRows = Result<Vec<Entry>, String>;
fn fetch(tool: &str, args: Vec<String>) -> ResultRows {
    if matches!(tool, "windows" | "window-tray") {
        return windows::list(args.first().map(String::as_str)).map_err(|e| e.to_string());
    }
    let mut child = Command::new("python3")
        .args(["-I", "-c", include_str!("backend.py"), tool])
        .env_remove("WAYLAND_SOCKET")
        .env_remove("X_PRIVILEGED_WAYLAND_SOCKET")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| e.to_string())?;
    child
        .stdin
        .take()
        .unwrap()
        .write_all(&serde_json::to_vec(&args).unwrap())
        .map_err(|e| e.to_string())?;
    let out = child.wait_with_output().map_err(|e| e.to_string())?;
    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr)
            .chars()
            .take(280)
            .collect());
    }
    serde_json::from_slice(&out.stdout).map_err(|e| e.to_string())
}
#[derive(Default)]
struct Meter {
    previous: Option<(u64, u64)>,
    cpu: Option<u64>,
    memory: Option<u64>,
}
impl Meter {
    fn sample(&mut self, stat: &str, mem: &str) {
        let ticks: Vec<u64> = stat
            .lines()
            .next()
            .unwrap_or("")
            .split_whitespace()
            .skip(1)
            .take(8)
            .filter_map(|v| v.parse().ok())
            .collect();
        if ticks.len() >= 5 {
            let total = ticks.iter().sum::<u64>();
            let idle = ticks[3] + ticks[4];
            self.cpu = self
                .previous
                .replace((total, idle))
                .and_then(|(last, free)| {
                    let elapsed = total.checked_sub(last)?;
                    (elapsed > 0)
                        .then(|| 100 * elapsed.saturating_sub(idle.saturating_sub(free)) / elapsed)
                });
        }
        let value = |key: &str| {
            mem.lines().find_map(|l| {
                l.strip_prefix(key)?
                    .split_whitespace()
                    .next()?
                    .parse::<u64>()
                    .ok()
            })
        };
        self.memory = value("MemTotal:")
            .filter(|t| *t > 0)
            .zip(value("MemAvailable:"))
            .map(|(total, available)| 100 * total.saturating_sub(available) / total);
    }
    fn refresh(&mut self) {
        self.sample(
            &std::fs::read_to_string("/proc/stat").unwrap_or_default(),
            &std::fs::read_to_string("/proc/meminfo").unwrap_or_default(),
        );
    }
}
struct Tool {
    meter: Meter,
    core: Core,
    popup: Option<window::Id>,
    kind: String,
    title: String,
    icon: String,
    rows: Vec<Entry>,
    query: String,
    busy: bool,
    error: Option<String>,
    generation: u64,
    pinned: Vec<String>,
    applications: Vec<cosmic::desktop::DesktopEntryData>,
    view_mode: String,
    group_windows: bool,
}
#[derive(Clone, Debug)]
enum Msg {
    Tick,
    Toggle,
    Close(window::Id),
    Query(String),
    Run(Vec<String>),
    Loaded(u64, ResultRows),
    Manage,
    TogglePin(String),
    ActivateApp(String),
    LaunchApp(String),
    SetView(String),
    ToggleGrouping,
}
impl Tool {
    fn pin_path() -> PathBuf {
        std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))
            .unwrap_or_else(|| PathBuf::from("."))
            .join("cosmic-applets/window-tray.json")
    }
    fn save_pins(&self) {
        let path = Self::pin_path();
        if let Some(parent) = path.parent() { let _ = std::fs::create_dir_all(parent); }
        if let Ok(data) = serde_json::to_vec_pretty(&self.pinned) { let _ = std::fs::write(path, data); }
    }
    fn icon_for(&self, id: &str, size: u16) -> Element<'_, Msg> {
        match self.applications.iter().find(|app| app.id == id).map(|app| &app.icon) {
            Some(freedesktop_desktop_entry::IconSource::Path(path)) => widget::icon::icon(widget::icon::from_path(path.clone())).size(size).into(),
            Some(freedesktop_desktop_entry::IconSource::Name(name)) => widget::icon::from_name(name.clone()).size(size).into(),
            None => widget::icon::from_name(id.to_lowercase()).size(size).into(),
        }
    }
    fn window_tray_panel(&self) -> Element<'_, Msg> {
        let mut ids = self.pinned.clone();
        for row in &self.rows {
            if let Some(id) = row.label.split_once("  ").and_then(|(meta, _)| meta.rsplit_once(" · ").map(|(_, id)| id.to_owned())) {
                if self.group_windows && !ids.contains(&id) { ids.push(id); }
                else if !self.group_windows { ids.push(format!("{id}\n{}", row.label)); }
            }
        }
        let mut tray = widget::row([]).spacing(4).align_y(cosmic::iced::Alignment::Center);
        for key in ids.iter().take(16) {
            let (id, title) = key.split_once('\n').map_or((key.as_str(), None), |(id, rest)| (id, Some(rest)));
            let icon = self.icon_for(id, 24);
            let content: Element<'_, Msg> = match (self.view_mode.as_str(), title) {
                ("titles", Some(t)) => text(t.split_once("  ").map_or(t, |(_, title)| title).to_owned()).into(),
                ("titles", None) => text(self.applications.iter().find(|a| a.id == id).map_or(id, |a| a.name.as_str()).to_owned()).into(),
                ("icons", _) => icon,
                (_, Some(t)) => widget::row([]).spacing(6).align_y(cosmic::iced::Alignment::Center).push(icon).push(text(t.split_once("  ").map_or(t, |(_, title)| title).to_owned())).into(),
                (_, None) => widget::row([]).spacing(6).align_y(cosmic::iced::Alignment::Center).push(icon).push(text(self.applications.iter().find(|a| a.id == id).map_or(id, |a| a.name.as_str()).to_owned())).into(),
            };
            let target = title.and_then(|t| t.split_once("  ").map(|(_, _)| t));
            let action = target.and_then(|t| self.rows.iter().find(|r| r.label == t).and_then(|r| r.actions.first().map(|(_, a)| a.clone())));
            tray = tray.push(button::custom(content).padding(5).on_press(action.map_or_else(|| Msg::ActivateApp(id.into()), Msg::Run)));
        }
        tray = tray.push(button::text("+").on_press(Msg::Manage));
        self.core.applet.autosize_window(tray).into()
    }
    fn run(&mut self, args: Vec<String>) -> Task<Msg> {
        self.busy = true;
        self.error = None;
        self.generation += 1;
        let n = self.generation;
        let kind = self.kind.clone();
        cosmic::Task::perform(
            async move {
                tokio::task::spawn_blocking(move || fetch(&kind, args))
                    .await
                    .unwrap_or_else(|e| Err(e.to_string()))
            },
            move |rows| cosmic::action::app(Msg::Loaded(n, rows)),
        )
    }
    fn clear(&mut self) {
        self.generation += 1;
        self.rows.clear();
        self.query.clear();
        self.error = None;
        self.busy = false;
    }

    fn pin_manager(&self) -> Element<'_, Msg> {
        let query = self.query.to_lowercase();
        let mut body = widget::column([]).spacing(10).width(420).padding(16)
            .push(text::heading("Pinned applications"))
            .push(widget::row([]).spacing(6)
                .push(button::text("Icons").on_press(Msg::SetView("icons".into())))
                .push(button::text("Titles").on_press(Msg::SetView("titles".into())))
                .push(button::text("Both").on_press(Msg::SetView("icons-titles".into())))
                .push(button::text(if self.group_windows { "Ungroup windows" } else { "Group by app" }).on_press(Msg::ToggleGrouping)))
            .push(widget::text_input("Search installed apps", &self.query).on_input(Msg::Query));
        let mut list = widget::column([]).spacing(4);
        for app in self.applications.iter().filter(|a| a.name.to_lowercase().contains(&query)).take(80) {
            let pinned = self.pinned.contains(&app.id);
            let item = widget::row([]).spacing(10).align_y(cosmic::iced::Alignment::Center)
                .push(self.icon_for(&app.id, 24))
                .push(widget::container(text(app.name.as_str())).width(Length::Fill))
                .push(button::text(if pinned { "Unpin" } else { "Pin" }).on_press(Msg::TogglePin(app.id.clone())));
            list = list.push(item);
        }
        body = body.push(widget::container(widget::scrollable(list)).max_height(420));
        self.core.applet.popup_container(body).into()
    }
}
impl cosmic::Application for Tool {
    type Executor = cosmic::executor::Default;
    type Flags = (String, String, String);
    type Message = Msg;
    const APP_ID: &'static str = "io.github.soltros.CosmicTools";
    fn core(&self) -> &Core {
        &self.core
    }
    fn core_mut(&mut self) -> &mut Core {
        &mut self.core
    }
    fn init(core: Core, (kind, title, icon): Self::Flags) -> (Self, Task<Msg>) {
        let config = Tool::pin_path();
        let pinned = std::fs::read(config).ok().and_then(|d| serde_json::from_slice(&d).ok()).unwrap_or_default();
        let locales = vec!["en_US".to_owned()];
        let applications = cosmic::desktop::load_applications(&locales, false, None).collect();
        (
            Self {
                core,
                meter: Meter::default(),
                kind,
                title,
                icon,
                popup: None,
                rows: vec![],
                query: String::new(),
                busy: false,
                error: None,
                generation: 0,
                pinned,
                applications,
                view_mode: "icons-titles".into(),
                group_windows: true,
            },
            Task::none(),
        )
    }
    fn on_close_requested(&self, id: window::Id) -> Option<Msg> {
        Some(Msg::Close(id))
    }
    fn view(&self) -> Element<'_, Msg> {
        if self.kind == "window-tray" { return self.window_tray_panel(); }
        if self.kind == "monitor"
            && let Some(cpu) = self.meter.cpu
        {
            let a = &self.core.applet;
            let label = match self.meter.memory {
                Some(ram) if a.is_horizontal() => format!("CPU {cpu}%  RAM {ram}%"),
                _ => format!("{cpu}%"),
            };
            return a
                .autosize_window(a.text_button(text(label), Msg::Toggle))
                .into();
        }
        self.core
            .applet
            .icon_button_from_handle(soltros_cosmic_applets::icons::panel_icon(
                &self.kind, &self.icon,
            ))
            .on_press(Msg::Toggle)
            .into()
    }
    fn view_window(&self, _: window::Id) -> Element<'_, Msg> {
        if self.kind == "window-tray" {
            return self.pin_manager();
        }
        if self.kind == "windows" {
            return self.pin_manager();
        }
        let mut body = widget::column([]).spacing(10).width(390).padding(14);
        let mut header =
            widget::row([]).push(widget::container(text::heading(&self.title)).width(Length::Fill));
        if self.busy {
            header = header.push(text("Working…"));
        } else {
            header = header.push(button::text("Refresh").on_press(Msg::Run(vec![])));
        }
        body = body.push(header);
        if let Some(e) = &self.error {
            body = body.push(text(e));
        }
        if self.rows.len() > 5
            || !self.query.is_empty()
            || matches!(self.kind.as_str(), "clipboard" | "windows")
        {
            body = body.push(widget::text_input("Search", &self.query).on_input(Msg::Query));
        }
        let q = self.query.to_lowercase();
        let mut list = widget::column([]).spacing(12);
        let mut count = 0;
        for item in self
            .rows
            .iter()
            .filter(|r| r.label.to_lowercase().contains(&q))
            .take(100)
        {
            count += 1;
            let mut row = widget::row([])
                .spacing(4)
                .push(widget::container(text(item.label.as_str())).width(Length::Fill));
            for (name, args) in &item.actions {
                let b = button::standard(name.as_str());
                row = row.push(if self.busy {
                    b
                } else {
                    b.on_press(Msg::Run(args.clone()))
                });
            }
            list = list.push(row);
        }
        if count == 0 && !self.busy && self.error.is_none() {
            list = list.push(text("No matching items"));
        }
        body = body.push(widget::container(widget::scrollable(list)).max_height(430));
        self.core.applet.popup_container(body).into()
    }

    fn subscription(&self) -> cosmic::iced::Subscription<Msg> {
        if matches!(self.kind.as_str(), "monitor" | "window-tray") {
            cosmic::iced::time::every(std::time::Duration::from_secs(3)).map(|_| Msg::Tick)
        } else {
            cosmic::iced::Subscription::none()
        }
    }
    fn update(&mut self, m: Msg) -> Task<Msg> {
        match m {
            Msg::Tick => {
                self.meter.refresh();
                if (self.popup.is_some() || self.kind == "window-tray") && !self.busy {
                    return self.run(vec![]);
                }
            }
            Msg::Manage => {
                if self.popup.is_none() {
                    let id = window::Id::unique();
                    self.popup = Some(id);
                    return Task::batch([
                        get_popup(self.core.applet.get_popup_settings(self.core.main_window_id().unwrap(), id, None, None, None)),
                        self.run(vec![]),
                    ]);
                }
            }
            Msg::Toggle => {
                if let Some(id) = self.popup.take() {
                    self.clear();
                    return destroy_popup(id);
                }
                let id = window::Id::unique();
                self.popup = Some(id);
                return Task::batch([
                    get_popup(self.core.applet.get_popup_settings(
                        self.core.main_window_id().unwrap(),
                        id,
                        None,
                        None,
                        None,
                    )),
                    self.run(vec![]),
                ]);
            }
            Msg::Close(id) if self.popup == Some(id) => {
                self.popup = None;
                self.clear();
            }
            Msg::Run(args) if !self.busy => return self.run(args),
            Msg::TogglePin(id) => {
                if let Some(i) = self.pinned.iter().position(|p| p == &id) { self.pinned.remove(i); }
                else { self.pinned.push(id); }
                self.save_pins();
            }
            Msg::SetView(view) => self.view_mode = view,
            Msg::ToggleGrouping => self.group_windows = !self.group_windows,
            Msg::ActivateApp(id) => {
                if let Some(row) = self.rows.iter().find(|r| r.label.split_once("  ").and_then(|(m, _)| m.rsplit_once(" · ").map(|(_, app)| app)) == Some(id.as_str())) {
                    if let Some((_, args)) = row.actions.first() { return self.run(args.clone()); }
                }
                return Task::perform(async move {
                    let _ = tokio::task::spawn_blocking(move || Command::new("gtk-launch").arg(id).status()).await;
                }, |_| cosmic::action::app(Msg::Tick));
            }
            Msg::LaunchApp(id) => { let _ = Command::new("gtk-launch").arg(id).spawn(); }
            Msg::Query(q) => self.query = q,
            Msg::Loaded(n, result) if self.generation == n => {
                self.busy = false;
                match result {
                    Err(e) => self.error = Some(e),
                    Ok(rows) => {
                        if rows.is_empty() && self.kind == "windows" && !self.rows.is_empty() {
                            if let Some(id) = self.popup.take() {
                                self.clear();
                                return destroy_popup(id);
                            }
                        }
                        self.rows = rows;
                    }
                }
            }
            _ => (),
        }
        Task::none()
    }
}
fn main() -> cosmic::iced::Result {
    let mut args = std::env::args().skip(1);
    cosmic::applet::run::<Tool>((
        args.next().expect("tool"),
        args.next().expect("title"),
        args.next().expect("icon"),
    ))
}

#[test]
fn meter_uses_cpu_deltas_and_available_memory() {
    let mut meter = Meter::default();
    meter.sample("cpu 20 0 0 80 0", "");
    assert_eq!(meter.cpu, None);
    meter.sample(
        "cpu 50 0 0 140 10",
        "MemTotal: 1000 kB\nMemAvailable: 400 kB",
    );
    assert_eq!(meter.cpu, Some(30));
    assert_eq!(meter.memory, Some(60));
    meter.sample("cpu 50 0 0 140 10", "MemTotal: 0 kB");
    assert_eq!(meter.cpu, None);
    assert_eq!(meter.memory, None);
}
