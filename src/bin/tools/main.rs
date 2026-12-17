mod theme_icons;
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
    collections::BTreeMap,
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
#[derive(Default, serde::Serialize, serde::Deserialize)]
#[serde(default)]
struct Groups {
    separate: bool,
    // A member mapped to itself opts out of automatic class matching.
    members: BTreeMap<String, String>,
}

impl Groups {
    fn save(&self) -> std::io::Result<()> {
        let path = Tool::pin_path().with_file_name("window-groups.json");
        std::fs::create_dir_all(path.parent().unwrap())?;
        std::fs::write(path, serde_json::to_vec_pretty(self)?)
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
    windows: Option<Vec<windows::Window>>,
    pinned: Vec<String>,
    applications: Vec<cosmic::desktop::DesktopEntryData>,
    view_mode: String,
    groups: Groups,
    context: Option<(String, Vec<windows::Window>)>,
    pointer_x: i32,
    chooser: Option<String>,
    editing: Option<String>,
}
#[derive(Clone, Debug)]
enum Msg {
    Surface(cosmic::surface::Action<Msg>),
    Tick,
    Toggle,
    Close(window::Id),
    Query(String),
    Run(Vec<String>),
    Loaded(u64, ResultRows),
    Windows(Result<Vec<windows::Window>, String>),
    Focus(windows::Window),
    PointerX(i32),
    Context(String, Vec<windows::Window>),
    WindowAction(windows::Window, windows::Action),
    Manage,
    TogglePin(String),
    ActivateApp(String),
    SetView(String),
    ToggleGrouping,
    Choose(String, cosmic::iced::Rectangle),
    EditGroup(Option<String>),
    Link(String, String),
}
impl Tool {
    fn pin_path() -> PathBuf {
        std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))
            .unwrap_or_else(|| PathBuf::from("."))
            .join("cosmic-applets/window-tray.json")
    }
    fn save_pins(&self) {
        let path = Self::pin_path();
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        if let Ok(data) = serde_json::to_vec_pretty(&self.pinned) {
            let _ = std::fs::write(path, data);
        }
    }
    fn icon_for(&self, id: &str, size: u16) -> Element<'_, Msg> {
        let source = self
            .applications
            .iter()
            .find(|app| app.id == id)
            .map(|app| &app.icon);
        if let Some(handle) = theme_icons::application(id, source) {
            widget::icon::icon(handle).size(size).into()
        } else {
            let initial = self
                .app_name(id)
                .chars()
                .next()
                .unwrap_or('?')
                .to_uppercase()
                .to_string();
            widget::container(text(initial).size(f32::from(size) * 0.6))
                .center(size)
                .into()
        }
    }
    fn app_id_for_window(&self, raw_id: &str) -> String {
        let norm = |s: &str| {
            s.to_lowercase()
                .replace(".desktop", "")
                .chars()
                .filter(char::is_ascii_alphanumeric)
                .collect::<String>()
        };
        let raw = norm(raw_id);
        if raw.is_empty() {
            return raw_id.to_owned();
        }
        self.applications
            .iter()
            .filter_map(|app| {
                let score = if app
                    .id
                    .eq_ignore_ascii_case(raw_id.trim_end_matches(".desktop"))
                {
                    4
                } else if app.wm_class.as_deref().is_some_and(|wm| norm(wm) == raw) {
                    3
                } else if norm(&app.id) == raw {
                    2
                } else if app
                    .id
                    .rsplit('.')
                    .next()
                    .is_some_and(|part| norm(part) == raw)
                    || norm(&app.name) == raw
                {
                    1
                } else {
                    return None;
                };
                Some(((score, self.pinned.contains(&app.id)), app))
            })
            .max_by_key(|(rank, _)| *rank)
            .map(|(_, app)| app.id.clone())
            .unwrap_or_else(|| raw_id.to_owned())
    }
    fn group_id<'a>(&'a self, app: &'a str) -> &'a str {
        if self.groups.separate || self.pinned.iter().any(|pin| pin == app) {
            return app;
        }
        if let Some(pin) = self.groups.members.get(app) {
            return if self.pinned.contains(pin) { pin } else { app };
        }
        // Different desktop entries can advertise the same StartupWMClass.
        // Only use this fallback if the class points to a single pin.
        let class = self
            .applications
            .iter()
            .find(|a| a.id == app)
            .and_then(|a| a.wm_class.as_deref())
            .unwrap_or(app);
        if class.is_empty() {
            return app;
        }
        let mut matches = self.applications.iter().filter(|a| {
            self.pinned.contains(&a.id)
                && (a.id.eq_ignore_ascii_case(class)
                    || a.wm_class
                        .as_deref()
                        .is_some_and(|wm| wm.eq_ignore_ascii_case(class)))
        });
        match (matches.next(), matches.next()) {
            (Some(pin), None) => &pin.id,
            _ => app,
        }
    }
    fn app_name<'a>(&'a self, id: &'a str) -> &'a str {
        self.applications
            .iter()
            .find(|a| a.id == id)
            .map_or(id, |a| a.name.as_str())
    }
    fn window_menu(&self, app: &str, targets: &[windows::Window]) -> Element<'_, Msg> {
        use cosmic::iced::core::text::{Ellipsize, EllipsizeHeightLimit};
        let mut list = widget::column([]).spacing(6).width(Length::Fill);
        let mut found = false;
        for w in self
            .windows
            .iter()
            .flatten()
            .filter(|w| targets.iter().any(|target| w.same_window(target)))
        {
            found = true;
            let title = if w.title.is_empty() {
                self.app_name(&w.app)
            } else {
                &w.title
            };
            list = list.push(
                widget::row([])
                    .spacing(10)
                    .padding(6)
                    .align_y(cosmic::iced::Alignment::Center)
                    .push(self.icon_for(&w.app, 22))
                    .push(
                        text(title.to_owned())
                            .width(Length::Fill)
                            .ellipsize(Ellipsize::End(EllipsizeHeightLimit::Lines(1))),
                    ),
            );
            for &(label, action) in &w.actions {
                list = list.push(
                    button::text(label)
                        .width(Length::Fill)
                        .on_press(Msg::WindowAction(w.clone(), action)),
                );
            }
            if w.actions.is_empty() {
                list = list.push(text("Window controls unavailable"));
            }
        }
        if !found && !targets.is_empty() {
            list = list.push(text("Window closed"));
        }
        if self.pinned.iter().any(|id| id == app) || self.applications.iter().any(|a| a.id == app) {
            let pinned = self.pinned.iter().any(|id| id == app);
            if targets.is_empty() && pinned {
                list = list.push(
                    button::text(format!("Open {}", self.app_name(app)))
                        .on_press(Msg::ActivateApp(app.to_owned())),
                );
            }
            list = list.push(
                button::text(if pinned {
                    "Unpin from tray"
                } else {
                    "Pin to tray"
                })
                .width(Length::Fill)
                .on_press(Msg::TogglePin(app.to_owned())),
            );
        }
        if let Some(error) = &self.error {
            list = list.push(text(error));
        }
        self.core
            .applet
            .popup_container(
                widget::container(widget::scrollable(list))
                    .width(360)
                    .max_height(440)
                    .padding(12),
            )
            .into()
    }

    fn chooser_view(&self, id: &str) -> Element<'_, Msg> {
        use cosmic::iced::core::text::{Ellipsize, EllipsizeHeightLimit};
        let mut list = widget::column([]).spacing(4);
        let mut count = 0;
        for w in self
            .windows
            .iter()
            .flatten()
            .filter(|w| self.group_id(&w.app) == id)
        {
            count += 1;
            let name = self.app_name(&w.app);
            let title = if w.title.is_empty() { name } else { &w.title };
            let mut meta = name.to_owned();
            if !w.workspace.is_empty() {
                meta.push_str(&format!("  ·  {}", w.workspace));
            }
            if w.active {
                meta.push_str("  ·  Active");
            }
            let info = widget::column([])
                .width(Length::Fill)
                .spacing(2)
                .push(
                    text(title.to_owned())
                        .width(Length::Fill)
                        .ellipsize(Ellipsize::End(EllipsizeHeightLimit::Lines(1))),
                )
                .push(text(meta).size(12));
            let row = widget::row([])
                .align_y(cosmic::iced::Alignment::Center)
                .spacing(12)
                .push(self.icon_for(&w.app, 28))
                .push(info);
            list = list.push(
                button::custom(row)
                    .width(Length::Fill)
                    .padding(10)
                    .class(if w.active {
                        cosmic::theme::Button::Standard
                    } else {
                        cosmic::theme::Button::Text
                    })
                    .on_press(Msg::Focus(w.clone())),
            );
        }
        if self.pinned.iter().any(|pin| pin == id)
            && self
                .windows
                .as_ref()
                .is_some_and(|ws| ws.iter().all(|w| w.app != id))
        {
            list = list.push(
                button::text(format!("Open {}", self.app_name(id)))
                    .on_press(Msg::ActivateApp(id.to_owned())),
            );
        }
        if count == 0 {
            list = list.push(text(self.error.as_deref().unwrap_or("No open windows")));
        }
        let body = widget::column([])
            .width(360)
            .spacing(8)
            .padding(12)
            .push(text::heading(self.app_name(id).to_owned()))
            .push(widget::container(widget::scrollable(list)).max_height(380));
        self.core.applet.popup_container(body).into()
    }
    fn window_tray_panel(&self) -> Element<'_, Msg> {
        let applet = &self.core.applet;
        let (width, height) = applet.suggested_size(false);
        let (along, across) = applet.suggested_padding(false);
        let (icon_size, padding) = if applet.is_horizontal() {
            (height, [across, along])
        } else {
            (width, [along, across])
        };
        let mut groups: Vec<(&str, Vec<&windows::Window>)> =
            self.pinned.iter().map(|id| (id.as_str(), vec![])).collect();
        for w in self.windows.iter().flatten() {
            let key = self.group_id(&w.app);
            if let Some((_, group)) = groups.iter_mut().find(|(id, g)| {
                !key.is_empty() && *id == key && (g.is_empty() || !self.groups.separate)
            }) {
                group.push(w);
            } else {
                groups.push((key, vec![w]));
            }
        }
        let mut tray = widget::row([])
            .spacing(4)
            .align_y(cosmic::iced::Alignment::Center);
        for (id, group) in groups {
            let active = group.iter().position(|w| w.active);
            let name = self
                .applications
                .iter()
                .find(|a| a.id == id)
                .map_or(id, |a| a.name.as_str());
            let title = match group.as_slice() {
                [w] if !w.title.is_empty() => w.title.clone(),
                [_, _, ..] => format!("{name} ({})", group.len()),
                _ => name.to_owned(),
            };
            let mut content = widget::row([])
                .spacing(5)
                .align_y(cosmic::iced::Alignment::Center);
            if self.view_mode != "titles" {
                content = content.push(self.icon_for(
                    if id.is_empty() {
                        "application-x-executable"
                    } else {
                        id
                    },
                    icon_size,
                ));
            }
            if self.view_mode != "icons" {
                let mut label: String = title.chars().take(21).collect();
                if label.len() < title.len() {
                    label.push('…');
                }
                content = content.push(text(label).size(13));
            }
            if group.len() > 1 && self.view_mode == "icons" {
                content = content.push(text(group.len().to_string()).size(12));
            }
            let tile = button::custom(content)
                .padding(padding)
                .class(if active.is_some() {
                    cosmic::theme::Button::Suggested
                } else if !group.is_empty() {
                    cosmic::theme::Button::Standard
                } else {
                    cosmic::theme::Button::Icon
                });
            let tile = match group.as_slice() {
                [] => tile.on_press_maybe(
                    self.windows
                        .as_ref()
                        .map(|_| Msg::ActivateApp(id.to_owned())),
                ),
                [w] if w.app == id => tile.on_press(Msg::Focus((*w).clone())),
                _ => tile
                    .on_press_with_rectangle(move |_, bounds| Msg::Choose(id.to_owned(), bounds)),
            };
            let tile = widget::mouse_area(tile).on_right_press(Msg::Context(
                id.to_owned(),
                group.into_iter().cloned().collect(),
            ));
            tray = tray.push(
                self.core
                    .applet
                    .applet_tooltip(
                        tile,
                        title,
                        self.popup.is_some(),
                        Msg::Surface,
                        self.core.main_window_id(),
                    )
                    .delay(std::time::Duration::from_millis(550)),
            );
        }
        tray = tray
            .push(button::text(if self.error.is_some() { "!" } else { "+" }).on_press(Msg::Manage));
        // Anchor context menus without running iced's recursive visible_bounds operation.
        let tray = widget::mouse_area(tray).on_move(|p| Msg::PointerX(p.x.round() as i32));
        self.core.applet.autosize_window(tray).into()
    }
    fn open_tray_popup(&mut self, x: i32, width: i32) -> Task<Msg> {
        if let Some(id) = self.popup.take() {
            self.clear();
            return destroy_popup(id);
        }
        let id = window::Id::unique();
        let mut settings = self.core.applet.get_popup_settings(
            self.core.main_window_id().unwrap(),
            id,
            None,
            None,
            None,
        );
        let rect = &mut settings.positioner.anchor_rect;
        rect.x = x;
        rect.width = width;
        self.popup = Some(id);
        get_popup(settings)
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
        self.context = None;
        self.chooser = None;
        self.editing = None;
        self.rows.clear();
        self.query.clear();
        if self.windows.is_some() || !matches!(self.kind.as_str(), "windows" | "window-tray") {
            self.error = None;
        }
        self.busy = false;
    }

    fn group_editor(&self, pin: &str) -> Element<'_, Msg> {
        let mut body = widget::column([])
            .width(360)
            .padding(14)
            .spacing(10)
            .push(button::text("‹  Dock settings").on_press(Msg::EditGroup(None)))
            .push(text::heading(format!("Group with {}", self.app_name(pin))))
            .push(widget::text_input("Search apps", &self.query).on_input(Msg::Query));
        let query = self.query.to_lowercase();
        let mut choices = BTreeMap::new();
        for w in self.windows.iter().flatten() {
            choices.insert(w.app.as_str(), self.app_name(&w.app));
        }
        for (id, parent) in &self.groups.members {
            if parent == pin {
                choices.insert(id, self.app_name(id));
            }
        }
        if !query.is_empty() {
            for a in &self.applications {
                choices.insert(&a.id, &a.name);
            }
        }
        let mut list = widget::column([]).spacing(4);
        let mut empty = true;
        for (id, name) in choices {
            if id.is_empty()
                || self.pinned.iter().any(|p| p == id)
                || !name.to_lowercase().contains(&query)
            {
                continue;
            }
            empty = false;
            let linked = self.group_id(id) == pin;
            let row = widget::row([])
                .spacing(8)
                .align_y(cosmic::iced::Alignment::Center)
                .push(self.icon_for(id, 24))
                .push(widget::container(text(name.to_owned())).width(Length::Fill))
                .push(
                    button::text(if linked { "Separate" } else { "Group" })
                        .on_press(Msg::Link(pin.to_owned(), id.to_owned())),
                );
            list = list.push(row);
        }
        if empty {
            list = list.push(text(if query.is_empty() {
                "Search for an unpinned app to add."
            } else {
                "No matching unpinned apps"
            }));
        }
        if let Some(error) = &self.error {
            body = body.push(text(error));
        }
        self.core
            .applet
            .popup_container(body.push(widget::container(widget::scrollable(list)).max_height(320)))
            .into()
    }
    fn pin_manager(&self) -> Element<'_, Msg> {
        let query = self.query.to_lowercase();
        let mut body = widget::column([])
            .spacing(10)
            .width(380)
            .padding(14)
            .push(text::heading("Dock settings"))
            .push(
                widget::row([])
                    .spacing(6)
                    .push(button::text("Icons").on_press(Msg::SetView("icons".into())))
                    .push(button::text("Titles").on_press(Msg::SetView("titles".into())))
                    .push(button::text("Both").on_press(Msg::SetView("icons-titles".into())))
                    .push(
                        button::text(if !self.groups.separate {
                            "Ungroup windows"
                        } else {
                            "Group by app"
                        })
                        .on_press(Msg::ToggleGrouping),
                    ),
            )
            .push(text("Pinned apps"))
            .push(widget::text_input("Search to add apps", &self.query).on_input(Msg::Query));
        if let Some(e) = &self.error {
            body = body.push(text(e));
        }
        let mut list = widget::column([]).spacing(4);
        let listed: Vec<_> = if query.is_empty() {
            self.applications
                .iter()
                .filter(|a| self.pinned.contains(&a.id))
                .collect()
        } else {
            self.applications
                .iter()
                .filter(|a| a.name.to_lowercase().contains(&query) && !self.pinned.contains(&a.id))
                .take(24)
                .collect()
        };
        let no_apps = listed.is_empty();
        for app in listed {
            let pinned = self.pinned.contains(&app.id);
            let item = widget::row([])
                .spacing(10)
                .align_y(cosmic::iced::Alignment::Center)
                .push(self.icon_for(&app.id, 24))
                .push(widget::container(text(app.name.as_str())).width(Length::Fill));
            let item = if pinned && !self.groups.separate {
                item.push(button::text("Group").on_press(Msg::EditGroup(Some(app.id.clone()))))
            } else {
                item
            };
            let item = item.push(
                button::text(if pinned { "Remove" } else { "Pin" })
                    .on_press(Msg::TogglePin(app.id.clone())),
            );
            list = list.push(item);
        }
        if no_apps {
            list = list.push(text(if query.is_empty() {
                "No pinned apps yet"
            } else {
                "No matching apps"
            }));
        }
        body = body.push(widget::container(widget::scrollable(list)).max_height(300));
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
        let pinned = std::fs::read(config)
            .ok()
            .and_then(|d| serde_json::from_slice(&d).ok())
            .unwrap_or_default();
        let locales = vec!["en_US".to_owned()];
        let applications = cosmic::desktop::load_applications(&locales, false, None).collect();
        let app = Self {
            windows: None,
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
            view_mode: "icons".into(),
            context: None,
            pointer_x: 0,
            chooser: None,
            editing: None,
            groups: std::fs::read(Self::pin_path().with_file_name("window-groups.json"))
                .ok()
                .and_then(|bytes| serde_json::from_slice(&bytes).ok())
                .unwrap_or_default(),
        };
        (app, Task::none())
    }
    fn on_close_requested(&self, id: window::Id) -> Option<Msg> {
        Some(Msg::Close(id))
    }
    fn view(&self) -> Element<'_, Msg> {
        if self.kind == "window-tray" {
            return self.window_tray_panel();
        }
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
            if let Some((app, targets)) = &self.context {
                return self.window_menu(app, targets);
            }
            if let Some(id) = &self.chooser {
                return self.chooser_view(id);
            }
            if let Some(pin) = &self.editing {
                return self.group_editor(pin);
            }
            return self.pin_manager();
        }
        if self.kind == "windows" {
            let q = self.query.to_lowercase();
            let mut list = widget::column([]).spacing(4);
            let mut count = 0;
            for w in self.windows.iter().flatten() {
                let label = format!("{} · {}  {}", w.workspace, w.app, w.title);
                if label.to_lowercase().contains(&q) {
                    count += 1;
                    list = list.push(button::text(label).on_press(Msg::Focus(w.clone())));
                }
            }
            if count == 0 {
                list = list.push(text(self.error.as_deref().unwrap_or(
                    if self.windows.is_none() {
                        "Connecting…"
                    } else {
                        "No matching windows"
                    },
                )));
            }
            return self
                .core
                .applet
                .popup_container(
                    widget::column([])
                        .width(350)
                        .padding(14)
                        .spacing(10)
                        .push(text::heading(&self.title))
                        .push(
                            widget::text_input("Search windows", &self.query).on_input(Msg::Query),
                        )
                        .push(widget::container(widget::scrollable(list)).max_height(420)),
                )
                .into();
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
        if matches!(self.kind.as_str(), "windows" | "window-tray") {
            cosmic::iced::Subscription::run(windows::subscribe)
        } else if self.kind == "monitor" {
            cosmic::iced::time::every(std::time::Duration::from_secs(3)).map(|_| Msg::Tick)
        } else {
            cosmic::iced::Subscription::none()
        }
    }
    fn update(&mut self, m: Msg) -> Task<Msg> {
        match m {
            Msg::Surface(action) => return cosmic::task::message(cosmic::Action::Surface(action)),
            Msg::Tick => {
                self.meter.refresh();
                if self.popup.is_some() && !self.busy {
                    return self.run(vec![]);
                }
            }
            Msg::Windows(Ok(mut windows)) => {
                if self.kind == "window-tray" {
                    for w in &mut windows {
                        w.app = self.app_id_for_window(&w.app);
                    }
                }
                self.windows = Some(windows);
                self.error = None;
            }
            Msg::Windows(Err(error)) => {
                self.windows = None;
                self.error = Some(error);
            }
            Msg::Focus(w) => {
                if let Err(e) = w.focus() {
                    self.error = Some(e);
                } else if let Some(id) = self.popup.take() {
                    self.clear();
                    return destroy_popup(id);
                }
            }
            Msg::WindowAction(w, action) => {
                if let Err(e) = w.apply(action) {
                    self.error = Some(e);
                } else if let Some(id) = self.popup.take() {
                    self.clear();
                    return destroy_popup(id);
                }
            }
            Msg::PointerX(x) => self.pointer_x = x,
            Msg::Context(app, targets) => {
                self.context = Some((app, targets));
                return self.open_tray_popup(self.pointer_x, 1);
            }
            Msg::Choose(app, bounds) => {
                self.chooser = Some(app);
                return self.open_tray_popup(bounds.x.round() as i32, bounds.width.round() as i32);
            }
            Msg::EditGroup(pin) => {
                self.editing = pin;
                self.query.clear();
            }
            Msg::Link(pin, app) => {
                if self.group_id(&app) == pin {
                    self.groups.members.insert(app.clone(), app);
                } else {
                    self.groups.members.insert(app, pin);
                }
                if let Err(e) = self.groups.save() {
                    self.error = Some(e.to_string());
                }
            }
            Msg::Manage | Msg::Toggle => {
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
                    if matches!(self.kind.as_str(), "windows" | "window-tray") {
                        Task::none()
                    } else {
                        self.run(vec![])
                    },
                ]);
            }
            Msg::Close(id) if self.popup == Some(id) => {
                self.popup = None;
                self.clear();
            }
            Msg::Run(args) if !self.busy => return self.run(args),
            Msg::TogglePin(id) => {
                self.groups
                    .members
                    .retain(|member, parent| member != &id && parent != &id);
                if let Err(e) = self.groups.save() {
                    self.error = Some(e.to_string());
                }
                if let Some(i) = self.pinned.iter().position(|p| p == &id) {
                    self.pinned.remove(i);
                } else {
                    self.pinned.push(id);
                }
                self.save_pins();
                if self.context.is_some()
                    && let Some(id) = self.popup.take()
                {
                    self.clear();
                    return destroy_popup(id);
                }
            }
            Msg::SetView(view) => self.view_mode = view,
            Msg::ToggleGrouping => {
                self.groups.separate = !self.groups.separate;
                if let Err(e) = self.groups.save() {
                    self.error = Some(e.to_string());
                }
            }
            Msg::ActivateApp(id) => {
                let Some(windows) = &self.windows else {
                    return Task::none();
                };
                if let Some(w) = windows.iter().find(|w| w.app == id) {
                    if let Err(e) = w.focus() {
                        self.error = Some(e);
                    }
                } else {
                    std::thread::spawn(move || {
                        let _ = Command::new("gtk-launch")
                            .arg(id)
                            .env_remove("WAYLAND_SOCKET")
                            .env_remove("X_PRIVILEGED_WAYLAND_SOCKET")
                            .status();
                    });
                }
                if let Some(id) = self.popup.take() {
                    self.clear();
                    return destroy_popup(id);
                }
            }
            Msg::Query(q) => self.query = q,
            Msg::Loaded(n, result) if self.generation == n => {
                self.busy = false;
                match result {
                    Err(e) => self.error = Some(e),
                    Ok(rows) => {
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
