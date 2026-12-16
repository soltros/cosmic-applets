use cosmic::{
    Element,
    app::{Core, Task},
    widget,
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

#[derive(Default)]
struct LaunchHub {
    core: Core,
    query: String,
    deadline: Option<Instant>,
}

#[derive(Debug, Clone)]
enum Message {
    Applications,
    Launcher,
    Edited(String),
    Submit(String),
    Tick,
    Blur,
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
        (
            Self {
                core,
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
            Message::Applications => Command::new("cosmic-app-library"),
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
            .on_press(Message::Applications);
        let content: Element<'_, Message> = if applet.is_horizontal() {
            let height = applet.suggested_size(false).1;
            let width = applet
                .suggested_bounds
                .as_ref()
                .filter(|r| r.width > 0.)
                .map_or(196., |r| {
                    (r.width - f32::from(height + 2 * applet.suggested_padding(false).0) - 4.)
                        .clamp(36., 196.)
                });
            let glass =
                widget::button::custom(widget::icon::from_name("system-search-symbolic").size(16))
                    .class(cosmic::theme::Button::Icon)
                    .padding(4)
                    .on_press(Message::Launcher);
            let search: Element<'_, Message> = if width < 110. {
                glass.into()
            } else {
                let field = widget::text_input("Search apps", self.query.as_str())
                    .width(cosmic::iced::Length::Fixed(width - 32.))
                    .size(14)
                    .padding([5, 8])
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
