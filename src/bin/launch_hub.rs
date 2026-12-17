use cosmic::{
    Element,
    app::{Core, Task},
    iced::{Length, Limits, window},
    widget::{self, button, text},
};
use std::{
    process::Command,
    time::{Duration, Instant},
};

const MENU_WIDTH: f32 = 780.;
const MENU_HEIGHT: f32 = 600.;
const MENU_SEARCH: &str = "launch-hub-menu-search";
const COLUMNS: usize = 6;
const PAGE_SIZE: usize = COLUMNS * 4;

// Both the Wayland positioner and libcosmic's autosizer default to 360 px.
fn menu_limits() -> Limits {
    Limits::NONE
        .min_width(MENU_WIDTH)
        .max_width(MENU_WIDTH)
        .min_height(MENU_HEIGHT)
        .max_height(MENU_HEIGHT)
}

fn menu_socket() -> std::io::Result<std::path::PathBuf> {
    dirs::runtime_dir()
        .map(|dir| dir.join("soltros-launch-hub.sock"))
        .ok_or_else(|| std::io::Error::other("XDG_RUNTIME_DIR is unset"))
}

fn listen_for_shortcut() -> impl cosmic::iced::futures::Stream<Item = Message> {
    use cosmic::iced::futures::SinkExt;
    use tokio::net::UnixListener;

    cosmic::iced::stream::channel(1, async |mut output| {
        let result = menu_socket().and_then(|path| {
            // A panel restart can leave the socket behind. Keep a live instance intact.
            if path.exists()
                && std::os::unix::net::UnixStream::connect(&path)
                    .is_err_and(|e| e.kind() == std::io::ErrorKind::ConnectionRefused)
            {
                std::fs::remove_file(&path)?;
            }
            UnixListener::bind(path)
        });
        let listener = match result {
            Ok(listener) => listener,
            Err(err) => {
                eprintln!("Launch Hub shortcut unavailable: {err}");
                return;
            }
        };
        while let Ok((mut stream, _)) = listener.accept().await {
            use tokio::io::AsyncReadExt;
            if matches!(
                tokio::time::timeout(Duration::from_secs(1), stream.read_u8()).await,
                Ok(Ok(1))
            ) && output.send(Message::ToggleMenu).await.is_err()
            {
                break;
            }
        }
    })
}

fn main() -> cosmic::iced::Result {
    if std::env::args_os().nth(1).as_deref() == Some(std::ffi::OsStr::new("--toggle-menu")) {
        use std::io::Write;
        if let Err(err) = menu_socket()
            .and_then(std::os::unix::net::UnixStream::connect)
            .and_then(|mut socket| socket.write_all(&[1]))
        {
            eprintln!("Cannot toggle Launch Hub: {err}");
            std::process::exit(1);
        }
        return Ok(());
    }
    cosmic::applet::run::<LaunchHub>(())
}

fn launcher(query: &str) -> Command {
    let mut cmd = Command::new("cosmic-launcher");
    if !query.is_empty() {
        cmd.args(["input", "--", query]);
    }
    cmd
}

struct Place {
    label: String,
    uri: String,
    icon: &'static str,
}

fn places() -> Vec<Place> {
    let mut items = Vec::new();
    for (label, icon, path) in [
        ("Home", "user-home", dirs::home_dir()),
        ("Desktop", "user-desktop", dirs::desktop_dir()),
        ("Documents", "folder-documents", dirs::document_dir()),
        ("Downloads", "folder-download", dirs::download_dir()),
        ("Pictures", "folder-pictures", dirs::picture_dir()),
        ("Music", "folder-music", dirs::audio_dir()),
        ("Videos", "folder-videos", dirs::video_dir()),
    ] {
        let Some(path) = path.or_else(|| dirs::home_dir().map(|home| home.join(label))) else {
            continue;
        };
        let Ok(uri) = url::Url::from_file_path(&path) else {
            continue;
        };
        if path.is_dir() && !items.iter().any(|item: &Place| item.uri == uri.as_str()) {
            items.push(Place {
                label: label.into(),
                icon,
                uri: uri.into(),
            });
        }
    }
    let files = dirs::config_dir()
        .into_iter()
        .flat_map(|dir| [dir.join("gtk-4.0/bookmarks"), dir.join("gtk-3.0/bookmarks")])
        .chain(dirs::home_dir().map(|home| home.join(".gtk-bookmarks")));
    for file in files {
        let Ok(data) = std::fs::read_to_string(file) else {
            continue;
        };
        for line in data.lines() {
            let (uri, alias) = line.split_once(' ').unwrap_or((line, ""));
            let Ok(target) = url::Url::parse(uri) else {
                continue;
            };
            if items
                .iter()
                .any(|item| item.uri.trim_end_matches('/') == uri.trim_end_matches('/'))
            {
                continue;
            }
            let leaf = target
                .path()
                .trim_end_matches('/')
                .rsplit('/')
                .next()
                .unwrap_or("");
            let label = if !alias.trim().is_empty() {
                alias.trim().to_owned()
            } else if leaf.is_empty() {
                target.host_str().unwrap_or("File System").to_owned()
            } else {
                percent_encoding::percent_decode_str(leaf)
                    .decode_utf8_lossy()
                    .into_owned()
            };
            items.push(Place {
                label,
                uri: uri.into(),
                icon: if target.scheme() == "file" {
                    "folder"
                } else {
                    "folder-remote"
                },
            });
        }
    }
    items
}

#[derive(Default)]
struct LaunchHub {
    core: Core,
    query: String,
    deadline: Option<Instant>,
    menu: Option<window::Id>,
    apps: Vec<cosmic::desktop::DesktopEntryData>,
    app_query: String,
    hovered_app: Option<String>,
    page: usize,
    last_scroll: Option<Instant>,
    show_places: bool,
    places: Vec<Place>,
}

#[derive(Debug, Clone)]
enum Message {
    Launcher,
    Edited(String),
    Submit(String),
    Tick,
    Blur,
    ToggleMenu,
    MenuOpened(window::Id),
    CloseMenu(window::Id),
    AppQuery(String),
    Hover(String, bool),
    Page(usize),
    Scroll(usize),
    Launch(String),
    Places(bool),
    OpenPlace(String),
}

impl cosmic::Application for LaunchHub {
    type Executor = cosmic::SingleThreadExecutor;
    type Flags = ();
    type Message = Message;
    const APP_ID: &'static str = "io.github.soltros.CosmicLaunchHub";

    fn core(&self) -> &Core {
        &self.core
    }
    fn core_mut(&mut self) -> &mut Core {
        &mut self.core
    }
    fn init(core: Core, _: ()) -> (Self, Task<Message>) {
        let locales = vec!["en_US".to_string()];
        let mut apps: Vec<_> = cosmic::desktop::load_applications(&locales, false, None)
            .filter(|app| app.exec.is_some())
            .collect();
        apps.sort_by_cached_key(|app| app.name.to_lowercase());
        (
            Self {
                core,
                apps,
                ..Default::default()
            },
            Task::none(),
        )
    }

    fn subscription(&self) -> cosmic::iced::Subscription<Message> {
        let menu_events = cosmic::iced::Subscription::batch([
            cosmic::iced::Subscription::run(listen_for_shortcut),
            window::open_events().map(Message::MenuOpened),
        ]);
        if self.deadline.is_some() {
            cosmic::iced::Subscription::batch([
                menu_events,
                cosmic::iced::time::every(Duration::from_millis(50)).map(|_| Message::Tick),
            ])
        } else {
            menu_events
        }
    }
    fn update(&mut self, message: Message) -> Task<Message> {
        let mut command = match message {
            Message::ToggleMenu => {
                self.hovered_app = None;
                if let Some(id) = self.menu.take() {
                    return cosmic::iced::platform_specific::shell::wayland::commands::popup::destroy_popup(id);
                }
                self.show_places = false;
                self.app_query.clear();
                self.page = 0;
                let id = window::Id::unique();
                self.menu = Some(id);
                let mut settings = self.core.applet.get_popup_settings(
                    self.core.main_window_id().unwrap(),
                    id,
                    None,
                    None,
                    None,
                );
                settings.positioner.size_limits = menu_limits();
                return cosmic::iced::platform_specific::shell::wayland::commands::popup::get_popup(
                    settings,
                );
            }
            Message::MenuOpened(id) => {
                // The popup's widget tree is available only after Wayland configures it.
                if self.menu == Some(id) {
                    return widget::text_input::focus(widget::Id::new(MENU_SEARCH));
                }
                return Task::none();
            }
            Message::CloseMenu(id) if self.menu == Some(id) => {
                self.menu = None;
                return Task::none();
            }
            Message::CloseMenu(_) => return Task::none(),
            Message::Hover(id, entered) => {
                if entered {
                    self.hovered_app = Some(id);
                } else if self.hovered_app.as_ref() == Some(&id) {
                    self.hovered_app = None;
                }
                return Task::none();
            }
            Message::AppQuery(query) => {
                self.hovered_app = None;
                self.page = 0;
                self.app_query = query;
                return Task::none();
            }
            Message::Page(page) | Message::Scroll(page) => {
                if matches!(message, Message::Scroll(_)) {
                    if self
                        .last_scroll
                        .is_some_and(|t| t.elapsed() < Duration::from_millis(220))
                    {
                        return Task::none();
                    }
                    self.last_scroll = Some(Instant::now());
                }
                self.hovered_app = None;
                self.page = page;
                return Task::none();
            }
            Message::Places(show) => {
                if show != self.show_places {
                    self.page = 0;
                    self.show_places = show;
                    self.app_query.clear();
                    self.hovered_app = None;
                    if show {
                        self.places = places();
                    }
                }
                return Task::none();
            }
            Message::OpenPlace(uri) => {
                let mut cmd = Command::new("gio");
                cmd.args(["open", &uri]);
                cmd
            }
            Message::Launch(id) => {
                let mut cmd = Command::new("gtk-launch");
                cmd.arg(id);
                cmd
            }
            Message::Edited(value) => {
                self.query = value;
                self.deadline =
                    (!self.query.is_empty()).then(|| Instant::now() + Duration::from_millis(450));
                return Task::none();
            }
            Message::Blur => {
                self.deadline = None;
                return Task::none();
            }
            Message::Tick if !self.deadline.is_some_and(|d| Instant::now() >= d) => {
                return Task::none();
            }
            Message::Submit(value) => launcher(&value),
            Message::Launcher | Message::Tick => launcher(&self.query),
        };
        self.query.clear();
        self.deadline = None;
        std::thread::spawn(move || {
            match command
                .env_remove("WAYLAND_SOCKET")
                .env_remove("X_PRIVILEGED_WAYLAND_SOCKET")
                .status()
            {
                Ok(s) if s.success() => (),
                Ok(s) => eprintln!("Launch Hub activation exited with {s}"),
                Err(e) => eprintln!("Launch Hub could not start the requested app: {e}"),
            }
        });
        self.menu.take().map_or_else(
            Task::none,
            cosmic::iced::platform_specific::shell::wayland::commands::popup::destroy_popup,
        )
    }

    fn view(&self) -> Element<'_, Message> {
        let applet = &self.core.applet;
        let icon = soltros_cosmic_applets::icons::panel_icon("launch-hub", "applications-other");
        let apps = applet
            .icon_button_from_handle(icon)
            .on_press(Message::ToggleMenu);
        let content: Element<'_, Message> = if applet.is_horizontal() {
            // COSMIC paints focus 2 px outside the input. Allow for pixel rounding too.
            const FOCUS_MARGIN: u16 = 3;
            const GAP: u16 = 4;
            let button_width =
                applet.suggested_size(false).0 + 2 * applet.suggested_padding(false).0;
            let field_width = applet
                .suggested_bounds
                .as_ref()
                .filter(|r| r.width > 0.)
                .map_or(192., |r| {
                    (r.width - f32::from(button_width + GAP)).min(224.)
                })
                - f32::from(2 * FOCUS_MARGIN);
            let search: Element<'_, Message> = if field_width < 138. {
                applet
                    .icon_button("system-search-symbolic")
                    .on_press(Message::Launcher)
                    .into()
            } else {
                let field = widget::search_input("Search", self.query.as_str())
                    .width(Length::Fixed(field_width))
                    .on_input(Message::Edited)
                    .on_paste(Message::Edited)
                    .on_submit(Message::Submit)
                    .on_unfocus(Message::Blur);
                // The native leading icon is decorative. Give just its 32px
                // slot a click target, leaving the rest of the field editable.
                let glass = widget::mouse_area(
                    widget::container(widget::row([]))
                        .width(32)
                        .height(Length::Fill),
                )
                .interaction(cosmic::iced::mouse::Interaction::Pointer)
                .on_press(Message::Launcher);
                widget::container(cosmic::iced::widget::Stack::new().push(field).push(glass))
                    .padding(FOCUS_MARGIN)
                    .into()
            };
            widget::row([])
                .spacing(GAP)
                .align_y(cosmic::iced::Alignment::Center)
                .push(apps)
                .push(search)
                .into()
        } else {
            widget::column([])
                .align_x(cosmic::iced::Alignment::Center)
                .push(apps)
                .push(
                    applet
                        .icon_button("system-search-symbolic")
                        .on_press(Message::Launcher),
                )
                .into()
        };
        applet.autosize_window(content).into()
    }

    fn on_close_requested(&self, id: window::Id) -> Option<Message> {
        Some(Message::CloseMenu(id))
    }

    fn view_window(&self, _: window::Id) -> Element<'_, Message> {
        let q = self.app_query.to_lowercase();
        use cosmic::iced::core::text::{Ellipsize, EllipsizeHeightLimit};
        let mut header = widget::row([])
            .spacing(8)
            .align_y(cosmic::iced::Alignment::Center);
        for (label, show) in [("Applications", false), ("Places", true)] {
            let tab = if self.show_places == show {
                button::suggested(label)
            } else {
                button::text(label)
            };
            header = header.push(tab.on_press(Message::Places(show)));
        }
        let caption = self
            .hovered_app
            .as_ref()
            .and_then(|id| self.apps.iter().find(|a| &a.id == id))
            .map_or("", |app| app.name.as_str());
        header = header
            .push(
                text(caption)
                    .width(Length::Fill)
                    .ellipsize(Ellipsize::End(EllipsizeHeightLimit::Lines(1))),
            )
            .push(button::text("×").on_press(Message::ToggleMenu));
        let placeholder = if self.show_places {
            "Search places"
        } else {
            "Search applications"
        };
        let body = widget::column([])
            .width(MENU_WIDTH)
            .height(MENU_HEIGHT)
            .padding(20)
            .spacing(16)
            .push(header)
            .push(
                widget::text_input(placeholder, &self.app_query)
                    .id(widget::Id::new(MENU_SEARCH))
                    .on_input(Message::AppQuery),
            );
        let content: Element<'_, Message> = if self.show_places {
            let mut grid = widget::column([]).spacing(8);
            let matches: Vec<_> = self
                .places
                .iter()
                .filter(|place| place.label.to_lowercase().contains(&q))
                .collect();
            for pair in matches.chunks(2) {
                let mut row = widget::row([]).spacing(12);
                for place in pair {
                    let item = widget::row([])
                        .spacing(14)
                        .align_y(cosmic::iced::Alignment::Center)
                        .push(widget::icon::from_name(place.icon).size(32))
                        .push(
                            text(place.label.as_str())
                                .width(Length::Fill)
                                .ellipsize(Ellipsize::End(EllipsizeHeightLimit::Lines(1))),
                        );
                    row = row.push(
                        button::custom(item)
                            .class(cosmic::theme::Button::Standard)
                            .width(352)
                            .padding(12)
                            .on_press(Message::OpenPlace(place.uri.clone())),
                    );
                }
                grid = grid.push(row);
            }
            if matches.is_empty() {
                grid = grid.push(text("No matching places"));
            }
            widget::scrollable(grid).height(Length::Fill).into()
        } else {
            let apps: Vec<_> = self
                .apps
                .iter()
                .filter(|app| {
                    app.name.to_lowercase().contains(&q) || app.id.to_lowercase().contains(&q)
                })
                .collect();
            let pages = apps.len().div_ceil(PAGE_SIZE).max(1);
            let page = self.page.min(pages - 1);
            let start = page * PAGE_SIZE;
            let mut grid = widget::column([])
                .spacing(8)
                .height(Length::Fill)
                .width(Length::Fill);
            for row in apps[start..(start + PAGE_SIZE).min(apps.len())].chunks(COLUMNS) {
                let mut line = widget::row([]).spacing(4);
                for app in row {
                    let icon: Element<'_, Message> = match &app.icon {
                        freedesktop_desktop_entry::IconSource::Path(path) => {
                            widget::icon::icon(widget::icon::from_path(path.clone()))
                                .size(48)
                                .into()
                        }
                        freedesktop_desktop_entry::IconSource::Name(name) => {
                            widget::icon::from_name(name.clone()).size(48).into()
                        }
                    };
                    let tile = button::custom(
                        widget::column([])
                            .align_x(cosmic::iced::Alignment::Center)
                            .spacing(6)
                            .push(icon)
                            .push(
                                text(app.name.as_str())
                                    .size(13)
                                    .width(108)
                                    .center()
                                    .ellipsize(Ellipsize::End(EllipsizeHeightLimit::Lines(1))),
                            ),
                    )
                    .padding([7, 6])
                    .class(cosmic::theme::Button::Icon)
                    .on_press(Message::Launch(app.id.clone()));
                    let tile = widget::mouse_area(tile)
                        .on_enter(Message::Hover(app.id.clone(), true))
                        .on_exit(Message::Hover(app.id.clone(), false));
                    line = line.push(tile);
                }
                grid = grid.push(line);
            }
            if apps.is_empty() {
                grid = grid.push(text("No matching applications"));
            }
            let mut content = widget::column([]).height(Length::Fill).push(grid);
            if pages > 1 {
                let previous = page.saturating_sub(1);
                let next = (page + 1).min(pages - 1);
                let mut pager = widget::row([])
                    .align_y(cosmic::iced::Alignment::Center)
                    .push(
                        button::text("‹")
                            .on_press_maybe((page > 0).then_some(Message::Page(previous))),
                    );
                if pages <= 16 {
                    for i in 0..pages {
                        let dot = if i == page { "●" } else { "○" };
                        pager = pager.push(
                            button::custom(text(dot).size(12))
                                .padding([6, 7])
                                .class(cosmic::theme::Button::Icon)
                                .on_press(Message::Page(i)),
                        );
                    }
                } else {
                    pager = pager.push(text(format!("{} / {pages}", page + 1)).size(13));
                }
                pager = pager.push(
                    button::text("›").on_press_maybe((page < next).then_some(Message::Page(next))),
                );
                content = content.push(
                    widget::container(pager)
                        .width(Length::Fill)
                        .align_x(cosmic::iced::Alignment::Center),
                );
                widget::mouse_area(content)
                    .on_scroll(move |delta| {
                        use cosmic::iced::mouse::ScrollDelta;
                        let (x, y) = match delta {
                            ScrollDelta::Lines { x, y } | ScrollDelta::Pixels { x, y } => (x, y),
                        };
                        let motion = if y.abs() >= x.abs() { y } else { x };
                        Message::Scroll(if motion < 0. {
                            next
                        } else if motion > 0. {
                            previous
                        } else {
                            page
                        })
                    })
                    .into()
            } else {
                content.into()
            }
        };
        let body = body.push(content);
        let surface = widget::container(body).style(|theme: &cosmic::Theme| {
            let palette = theme.cosmic();
            let mut background: cosmic::iced::Color = palette.background(false).base.into();
            background.a = 1.;
            cosmic::iced::widget::container::Style {
                background: Some(background.into()),
                border: cosmic::iced::Border {
                    radius: palette.corner_radii.radius_m.into(),
                    width: 1.,
                    color: palette.background(false).divider.into(),
                },
                ..Default::default()
            }
        });
        self.core
            .applet
            .popup_container(surface)
            .limits(menu_limits())
            .into()
    }
}

#[cfg(test)]
fn type_f() -> cosmic::iced::Event {
    use cosmic::iced::{Event, keyboard};
    let key = keyboard::Key::Character("f".into());
    Event::Keyboard(keyboard::Event::KeyPressed {
        key: key.clone(),
        modified_key: key,
        physical_key: keyboard::key::Physical::Unidentified(
            keyboard::key::NativeCode::Unidentified,
        ),
        location: keyboard::Location::Standard,
        modifiers: keyboard::Modifiers::default(),
        repeat: false,
        text: Some("f".into()),
    })
}

#[test]
fn panel_accepts_keyboard_input() {
    use cosmic::{
        Application, Renderer,
        iced::{
            core::{Event, Font, Point, Size, clipboard, mouse},
            runtime::UserInterface,
        },
    };
    let app = LaunchHub {
        core: Core::default(),
        ..Default::default()
    };
    let mut renderer = Renderer::new(Font::DEFAULT, 14.0.into());
    let mut ui = UserInterface::build(
        app.view(),
        Size::new(280., 64.),
        Default::default(),
        &mut renderer,
    );
    let mut actions = Vec::new();
    let button = mouse::Button::Left;
    let glass = f32::from(
        app.core.applet.suggested_size(false).0 + 2 * app.core.applet.suggested_padding(false).0,
    ) + 4.
        + 12.;
    for x in [12., glass, 150.] {
        let events = [
            Event::Mouse(mouse::Event::ButtonPressed(button)),
            Event::Mouse(mouse::Event::ButtonReleased(button)),
        ];
        let _ = ui.update(
            &events,
            mouse::Cursor::Available(Point::new(x, 18.)),
            &mut renderer,
            &mut clipboard::Null,
            &mut actions,
        );
    }

    let _ = ui.update(
        &[type_f()],
        mouse::Cursor::Available(Point::new(150., 18.)),
        &mut renderer,
        &mut clipboard::Null,
        &mut actions,
    );
    actions.retain(|m| !matches!(m, Message::Blur));
    assert!(
        matches!(&actions[..],[Message::ToggleMenu,Message::Launcher, Message::Edited(s)] if s=="f"),
        "{actions:?}"
    );
}

#[test]
fn menu_accepts_first_key_without_click() {
    use cosmic::iced::{
        futures::{FutureExt, StreamExt},
        runtime::{Action, task},
    };
    use cosmic::{
        Application, Renderer,
        iced::{
            core::{Font, Size, clipboard, mouse},
            runtime::UserInterface,
        },
    };
    let id = window::Id::unique();
    let mut app = LaunchHub {
        menu: Some(id),
        ..Default::default()
    };
    let focus = app.update(Message::MenuOpened(id));
    let mut stream = task::into_stream(focus).unwrap();
    let Some(Some(Action::Widget(mut operation))) = stream.next().now_or_never() else {
        panic!("Opening the menu must immediately request search focus");
    };
    let mut renderer = Renderer::new(Font::DEFAULT, 14.0.into());
    let mut ui = UserInterface::build(
        app.view_window(id),
        Size::new(MENU_WIDTH, MENU_HEIGHT),
        Default::default(),
        &mut renderer,
    );
    ui.operate(&renderer, operation.as_mut());
    let mut actions = Vec::new();
    let _ = ui.update(
        &[type_f()],
        mouse::Cursor::Unavailable,
        &mut renderer,
        &mut clipboard::Null,
        &mut actions,
    );
    assert!(
        matches!(&actions[..], [Message::AppQuery(s)] if s == "f"),
        "{actions:?}"
    );
}

#[test]
fn query_is_one_argument() {
    let cmd = launcher("- test café");
    assert_eq!(
        cmd.get_args().collect::<Vec<_>>(),
        ["input", "--", "- test café"]
    );
}

#[test]
fn leaving_field_cancels_pending_search() {
    use cosmic::Application;
    let mut app = LaunchHub::default();
    let _ = app.update(Message::Edited("fi".into()));
    assert!(app.deadline.is_some());
    let _ = app.update(Message::Blur);
    assert!(app.deadline.is_none());
    let _ = app.update(Message::Edited(String::new()));
    assert!(app.deadline.is_none());
}
