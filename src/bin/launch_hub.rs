use cosmic::{
    Element,
    app::{Core, Task},
    widget,
};
use std::process::Command;

fn main() -> cosmic::iced::Result {
    cosmic::applet::run::<LaunchHub>(())
}

struct LaunchHub {
    core: Core,
}

#[derive(Debug, Clone)]
enum Message {
    Applications,
    Launcher,
    Surface(cosmic::surface::Action<Message>),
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
        (Self { core }, Task::none())
    }

    fn update(&mut self, message: Message) -> Task<Message> {
        let program = match message {
            Message::Applications => "cosmic-app-library",
            Message::Launcher => "cosmic-launcher",
            Message::Surface(action) => {
                return cosmic::task::message(cosmic::Action::Surface(action));
            }
        };
        std::thread::spawn(move || {
            // Connect to the desktop via WAYLAND_DISPLAY, outside the panel's nested compositor.
            match Command::new(program)
                .env_remove("WAYLAND_SOCKET")
                .env_remove("X_PRIVILEGED_WAYLAND_SOCKET")
                .status()
            {
                Ok(status) if status.success() => (),
                Ok(status) => eprintln!("{program} exited with {status}"),
                Err(error) => eprintln!("Could not start {program}: {error}"),
            }
        });
        Task::none()
    }

    fn view(&self) -> Element<'_, Message> {
        let applet = &self.core.applet;
        let button = applet
            .icon_button("view-app-grid-symbolic")
            .on_press(Message::Applications);
        let area = widget::mouse_area(button).on_right_press(Message::Launcher);
        let tooltip = applet.applet_tooltip(
            area,
            "Click for Applications • Right-click for Launcher",
            false,
            Message::Surface,
            self.core.main_window_id(),
        );
        applet.autosize_window(tooltip).into()
    }
}

#[test]
fn clicks_trigger_exactly_one_action() {
    use cosmic::{
        Application, Renderer,
        iced::{
            core::{Event, Font, Point, Size, clipboard, mouse},
            runtime::UserInterface,
        },
    };
    let app = LaunchHub {
        core: Core::default(),
    };
    let mut renderer = Renderer::new(Font::DEFAULT, 14.0.into());
    let mut ui = UserInterface::build(
        app.view(),
        Size::new(48., 48.),
        Default::default(),
        &mut renderer,
    );
    let mut actions = Vec::new();
    for button in [mouse::Button::Left, mouse::Button::Right] {
        let events = [
            Event::Mouse(mouse::Event::ButtonPressed(button)),
            Event::Mouse(mouse::Event::ButtonReleased(button)),
        ];
        let _ = ui.update(
            &events,
            mouse::Cursor::Available(Point::new(12., 12.)),
            &mut renderer,
            &mut clipboard::Null,
            &mut actions,
        );
    }
    actions.retain(|message| !matches!(message, Message::Surface(_)));
    assert!(
        matches!(&actions[..], [Message::Applications, Message::Launcher]),
        "{actions:?}"
    );
}
