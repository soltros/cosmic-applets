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
    if tool == "windows" {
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
struct Tool {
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
        self.core
            .applet
            .icon_button(&self.icon)
            .on_press(Msg::Toggle)
            .into()
    }
    fn view_window(&self, _: window::Id) -> Element<'_, Msg> {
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
        if self.popup.is_some() && self.kind == "monitor" {
            cosmic::iced::time::every(std::time::Duration::from_secs(3)).map(|_| Msg::Run(vec![]))
        } else {
            cosmic::iced::Subscription::none()
        }
    }
    fn update(&mut self, m: Msg) -> Task<Msg> {
        match m {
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
