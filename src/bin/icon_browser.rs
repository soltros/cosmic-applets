use cosmic::{
    Element,
    app::{Core, Settings, Task},
    iced::{self, Length},
    widget::{self, button, text},
};
use std::{collections::HashSet, path::PathBuf};

const APP_ID: &str = "io.github.soltros.CosmicIconBrowser";

#[derive(Clone, Debug)]
struct IconFile {
    name: String,
    theme: String,
    path: PathBuf,
}

fn icon_roots() -> Vec<PathBuf> {
    let mut roots = Vec::new();
    if let Some(data) = std::env::var_os("XDG_DATA_HOME") {
        roots.push(PathBuf::from(data).join("icons"));
    } else if let Some(home) = std::env::var_os("HOME") {
        roots.push(PathBuf::from(home).join(".local/share/icons"));
    }
    if let Some(dirs) = std::env::var_os("XDG_DATA_DIRS") {
        roots.extend(std::env::split_paths(&dirs).map(|p| p.join("icons")));
    } else {
        roots.extend([
            PathBuf::from("/usr/local/share/icons"),
            PathBuf::from("/usr/share/icons"),
        ]);
    }
    roots.push(PathBuf::from("/usr/share/pixmaps"));
    roots
}

fn collect_icons() -> Vec<IconFile> {
    let mut icons = Vec::new();
    let mut seen = HashSet::new();
    for root in icon_roots() {
        let Ok(themes) = std::fs::read_dir(&root) else {
            continue;
        };
        for theme in themes.flatten() {
            let theme_name = theme.file_name().to_string_lossy().into_owned();
            if !theme.file_type().is_ok_and(|t| t.is_dir()) {
                continue;
            }
            let mut pending = vec![theme.path()];
            while let Some(dir) = pending.pop() {
                let Ok(entries) = std::fs::read_dir(dir) else {
                    continue;
                };
                for entry in entries.flatten() {
                    let path = entry.path();
                    let Ok(kind) = entry.file_type() else {
                        continue;
                    };
                    if kind.is_dir() {
                        pending.push(path);
                    } else if kind.is_file() {
                        let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
                            continue;
                        };
                        if !["svg", "png", "xpm"].contains(&ext.to_ascii_lowercase().as_str()) {
                            continue;
                        }
                        if !seen.insert(path.clone()) {
                            continue;
                        }
                        let Some(name) = path.file_stem().and_then(|n| n.to_str()) else {
                            continue;
                        };
                        icons.push(IconFile {
                            name: name.to_owned(),
                            theme: theme_name.clone(),
                            path,
                        });
                    }
                }
            }
        }
    }
    icons.sort_by(|a, b| a.name.cmp(&b.name).then(a.theme.cmp(&b.theme)));
    icons
}

#[derive(Default)]
struct IconBrowser {
    core: Core,
    icons: Vec<IconFile>,
    query: String,
    selected: Option<usize>,
    copied: bool,
}

#[derive(Clone, Debug)]
enum Message {
    Search(String),
    Select(usize),
    Copy(String),
}

impl cosmic::Application for IconBrowser {
    type Executor = cosmic::executor::Default;
    type Flags = ();
    type Message = Message;
    const APP_ID: &'static str = APP_ID;

    fn core(&self) -> &Core {
        &self.core
    }
    fn core_mut(&mut self) -> &mut Core {
        &mut self.core
    }

    fn init(core: Core, (): ()) -> (Self, Task<Message>) {
        (
            Self {
                core,
                icons: collect_icons(),
                ..Default::default()
            },
            Task::none(),
        )
    }

    fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::Search(query) => {
                self.query = query;
                self.selected = None;
                self.copied = false;
            }
            Message::Select(index) => {
                self.selected = Some(index);
                self.copied = false;
            }
            Message::Copy(name) => {
                self.copied = true;
                return iced::clipboard::write(name);
            }
        }
        Task::none()
    }

    fn view(&self) -> Element<'_, Message> {
        let query = self.query.to_lowercase();
        let matches: Vec<(usize, &IconFile)> = self
            .icons
            .iter()
            .enumerate()
            .filter(|(_, icon)| {
                query.is_empty()
                    || icon.name.to_lowercase().contains(&query)
                    || icon.theme.to_lowercase().contains(&query)
            })
            .take(600)
            .collect();

        let mut content = widget::column([])
            .spacing(12)
            .padding(20)
            .width(Length::Fill);
        content = content.push(text::heading("Icon Browser"));
        content = content.push(text(format!(
            "{} icons installed · search by name or theme",
            self.icons.len()
        )));
        content =
            content.push(widget::text_input("Search icons", &self.query).on_input(Message::Search));

        if let Some(index) = self.selected {
            if let Some(icon) = self.icons.get(index) {
                let mut detail = widget::row([])
                    .spacing(12)
                    .align_y(iced::Alignment::Center)
                    .push(widget::icon::icon(widget::icon::from_path(icon.path.clone())).size(48))
                    .push(
                        widget::column([])
                            .spacing(4)
                            .push(text(icon.name.as_str()))
                            .push(text(format!("{} · {}", icon.theme, icon.path.display()))),
                    );
                detail = detail.push(
                    button::text(if self.copied { "Copied" } else { "Copy name" })
                        .on_press(Message::Copy(icon.name.clone())),
                );
                content = content.push(widget::container(detail).padding(10));
            }
        }

        let mut grid = widget::column([]).spacing(6);
        for row in matches.chunks(6) {
            let mut line = widget::row([]).spacing(6).width(Length::Fill);
            for (index, icon) in row {
                let label = format!("{}\n{}", icon.name, icon.theme);
                let card = widget::column([])
                    .spacing(4)
                    .align_x(iced::Alignment::Center)
                    .push(widget::icon::icon(widget::icon::from_path(icon.path.clone())).size(32))
                    .push(text(label).size(11));
                line = line.push(
                    button::custom(card)
                        .padding(8)
                        .width(Length::Fill)
                        .on_press(Message::Select(*index)),
                );
            }
            grid = grid.push(line);
        }
        if matches.is_empty() {
            grid = grid.push(text("No matching icons"));
        }
        content = content.push(widget::container(widget::scrollable(grid)).height(Length::Fill));
        content.into()
    }
}

fn main() -> iced::Result {
    cosmic::app::run::<IconBrowser>(Settings::default(), ())
}
