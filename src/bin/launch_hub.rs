use cosmic::{
    Element,
    app::{Core, Task},
    iced::{Length, window},
    widget::{self, button, text},
};
use std::{
    process::Command,
    time::{Duration, Instant},
};

fn main() -> cosmic::iced::Result {
    cosmic::applet::run::<LaunchHub>(())
}

fn launcher(query: &str) -> Command {
    let mut cmd = Command::new("cosmic-launcher");
    if !query.is_empty() {
        cmd.args(["input", "--", query]);
    }
    cmd
}

fn search_field_style(focused: bool) -> cosmic::widget::text_input::Appearance {
    let color = cosmic::iced::Color::from_rgb;
    cosmic::widget::text_input::Appearance {
        background: cosmic::iced::Color::WHITE.into(),
        border_radius: 7.0.into(),
        border_offset: None,
        border_width: if focused { 2.0 } else { 1.0 },
        border_color: if focused {
            color(0.20, 0.45, 0.95)
        } else {
            color(0.72, 0.72, 0.72)
        },
        label_color: cosmic::iced::Color::BLACK,
        placeholder_color: color(0.38, 0.38, 0.38),
        selected_text_color: cosmic::iced::Color::WHITE,
        selected_fill: color(0.20, 0.45, 0.95),
        icon_color: Some(cosmic::iced::Color::BLACK),
        text_color: Some(cosmic::iced::Color::BLACK),
    }
}

#[derive(Default)]
struct LaunchHub {
    core: Core,
    query: String,
    deadline: Option<Instant>,
    menu: Option<window::Id>,
    apps: Vec<cosmic::desktop::DesktopEntryData>,
    app_query: String,
}

#[derive(Debug, Clone)]
enum Message {
    Launcher,
    Edited(String),
    Submit(String),
    Tick,
    Blur,
    ToggleMenu,
    CloseMenu(window::Id),
    AppQuery(String),
    Launch(String),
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
        let apps = cosmic::desktop::load_applications(&locales, false, None)
            .filter(|app| app.exec.is_some())
            .collect();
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
        if self.deadline.is_some() {
            cosmic::iced::time::every(Duration::from_millis(50)).map(|_| Message::Tick)
        } else {
            cosmic::iced::Subscription::none()
        }
    }
    fn update(&mut self, message: Message) -> Task<Message> {
        let mut command = match message {
            Message::ToggleMenu => {
                if let Some(id) = self.menu.take() {
                    return cosmic::iced::platform_specific::shell::wayland::commands::popup::destroy_popup(id);
                }
                let id = window::Id::unique();
                self.menu = Some(id);
                return cosmic::iced::platform_specific::shell::wayland::commands::popup::get_popup(
                    self.core.applet.get_popup_settings(
                        self.core.main_window_id().unwrap(),
                        id,
                        None,
                        None,
                        None,
                    ),
                );
            }
            Message::CloseMenu(id) if self.menu == Some(id) => {
                self.menu = None;
                return Task::none();
            }
            Message::CloseMenu(_) => return Task::none(),
            Message::AppQuery(query) => {
                self.app_query = query;
                return Task::none();
            }
            Message::Launch(id) => {
                self.menu = None;
                std::thread::spawn(move || {
                    let _ = Command::new("gtk-launch").arg(id).spawn();
                });
                return Task::none();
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
        Task::none()
    }

    fn view(&self) -> Element<'_, Message> {
        let applet = &self.core.applet;
        let icon = soltros_cosmic_applets::icons::panel_icon("launch-hub", "applications-other");
        let apps = applet
            .icon_button_from_handle(icon)
            .on_press(Message::ToggleMenu);
        let content: Element<'_, Message> = if applet.is_horizontal() {
            let button_width =
                applet.suggested_size(false).0 + 2 * applet.suggested_padding(false).0;
            let field_width = applet
                .suggested_bounds
                .as_ref()
                .filter(|r| r.width > 0.)
                .map_or(164., |r| {
                    (r.width - f32::from(button_width) - 32.).clamp(36., 196.)
                });
            let glass =
                widget::button::custom(widget::icon::from_name("system-search-symbolic").size(16))
                    .class(cosmic::theme::Button::Icon)
                    .padding(4)
                    .on_press(Message::Launcher);
            let search: Element<'_, Message> = if field_width < 110. {
                glass.into()
            } else {
                let field = widget::text_input("Search apps", self.query.as_str())
                    .width(cosmic::iced::Length::Fixed(field_width))
                    .size(14)
                    .padding([5, 8])
                    .style(cosmic::theme::TextInput::Custom {
                        active: Box::new(|_| search_field_style(false)),
                        error: Box::new(|_| search_field_style(false)),
                        hovered: Box::new(|_| search_field_style(false)),
                        focused: Box::new(|_| search_field_style(true)),
                        disabled: Box::new(|_| search_field_style(false)),
                    })
                    .on_input(Message::Edited)
                    .on_paste(Message::Edited)
                    .on_submit(Message::Submit)
                    .on_unfocus(Message::Blur);
                widget::row([])
                    .spacing(4)
                    .align_y(cosmic::iced::Alignment::Center)
                    .push(glass)
                    .push(field)
                    .into()
            };
            widget::row([])
                .spacing(4)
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
        let apps: Vec<_> = self
            .apps
            .iter()
            .filter(|app| app.name.to_lowercase().contains(&q))
            .take(90)
            .collect();
        let mut body = widget::column([]).spacing(12).width(440).padding(18);
        body = body.push(
            widget::text_input("Find an application", &self.app_query).on_input(Message::AppQuery),
        );
        let mut grid = widget::column([]).spacing(6);
        for row in apps.chunks(4) {
            let mut line = widget::row([]).spacing(6).width(Length::Fill);
            for app in row {
                let card = widget::column([])
                    .spacing(8)
                    .align_x(cosmic::iced::Alignment::Center)
                    .push(widget::icon::from_name(app.id.to_lowercase()).size(32))
                    .push(text(app.name.as_str()).size(12));
                line = line.push(
                    button::custom(card)
                        .padding(10)
                        .width(Length::Fill)
                        .on_press(Message::Launch(app.id.clone())),
                );
            }
            grid = grid.push(line);
        }
        if apps.is_empty() {
            grid = grid.push(text("No matching applications"));
        }
        body = body.push(widget::container(widget::scrollable(grid)).max_height(420));
        self.core.applet.popup_container(body).into()
    }
}

#[test]
fn panel_accepts_keyboard_input() {
    use cosmic::{
        Application, Renderer,
        iced::{
            core::{Event, Font, Point, Size, clipboard, keyboard, mouse},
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

    let key = keyboard::Key::Character("f".into());
    let event = Event::Keyboard(keyboard::Event::KeyPressed {
        key: key.clone(),
        modified_key: key,
        physical_key: keyboard::key::Physical::Unidentified(
            keyboard::key::NativeCode::Unidentified,
        ),
        location: keyboard::Location::Standard,
        modifiers: keyboard::Modifiers::default(),
        repeat: false,
        text: Some("f".into()),
    });
    let _ = ui.update(
        &[event],
        mouse::Cursor::Available(Point::new(150., 18.)),
        &mut renderer,
        &mut clipboard::Null,
        &mut actions,
    );
    actions.retain(|m| !matches!(m, Message::Blur));
    assert!(
        matches!(&actions[..],[Message::Applications,Message::Launcher, Message::Edited(s)] if s=="f"),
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
