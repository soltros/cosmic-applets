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
    io::Write,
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
}
#[derive(Clone, Debug)]
enum Msg {
    Tick,
    Toggle,
    Close(window::Id),
    Query(String),
    Run(Vec<String>),
    Loaded(u64, ResultRows),
}
impl Tool {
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

    fn window_tray(&self) -> Element<'_, Msg> {
        let query = self.query.to_lowercase();
        let matches: Vec<_> = self
            .rows
            .iter()
            .filter(|row| row.label.to_lowercase().contains(&query))
            .take(60)
            .collect();
        let mut body = widget::column([]).spacing(12).width(620).padding(18);
        let mut header = widget::row([])
            .spacing(8)
            .align_y(cosmic::iced::Alignment::Center)
            .push(
                widget::container(
                    widget::column([])
                        .spacing(2)
                        .push(text::heading("Window Tray"))
                        .push(text(format!("{} open windows", self.rows.len()))),
                )
                .width(Length::Fill),
            );
        if !self.busy {
            header = header.push(button::text("Refresh").on_press(Msg::Run(vec![])));
        }
        body = body
            .push(header)
            .push(widget::text_input("Search open windows", &self.query).on_input(Msg::Query));
        if let Some(error) = &self.error {
            body = body.push(text(error.as_str()));
        }
        let mut grid = widget::column([]).spacing(8);
        for row in matches.chunks(3) {
            let mut line = widget::row([]).spacing(8).width(Length::Fill);
            for item in row {
                let (meta, title) = item
                    .label
                    .split_once("  ")
                    .unwrap_or(("Window", &item.label));
                let app_id = meta.rsplit_once(" · ").map(|(_, id)| id).unwrap_or(meta);
                let card = widget::column([])
                    .spacing(8)
                    .align_x(cosmic::iced::Alignment::Center)
                    .push(widget::icon::from_name(app_id.to_lowercase()).size(30))
                    .push(text(title.trim()).size(14))
                    .push(text(meta.trim()).size(11));
                let action = item
                    .actions
                    .first()
                    .map(|(_, args)| args.clone())
                    .unwrap_or_default();
                line = line.push(
                    button::custom(card)
                        .padding(12)
                        .width(Length::Fill)
                        .on_press(Msg::Run(action)),
                );
            }
            grid = grid.push(line);
        }
        if matches.is_empty() {
            grid = grid.push(text(if self.rows.is_empty() {
                "No open windows"
            } else {
                "No matching windows"
            }));
        }
        body = body.push(widget::container(widget::scrollable(grid)).max_height(460));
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
            },
            Task::none(),
        )
    }
    fn on_close_requested(&self, id: window::Id) -> Option<Msg> {
        Some(Msg::Close(id))
    }
    fn view(&self) -> Element<'_, Msg> {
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
            return self.window_tray();
        }
        if self.kind == "windows" {
            return self.window_tray();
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
        if self.kind == "monitor" {
            cosmic::iced::time::every(std::time::Duration::from_secs(3)).map(|_| Msg::Tick)
        } else {
            cosmic::iced::Subscription::none()
        }
    }
    fn update(&mut self, m: Msg) -> Task<Msg> {
        match m {
            Msg::Tick => {
                self.meter.refresh();
                if self.popup.is_some() && !self.busy {
                    return self.run(vec![]);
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
