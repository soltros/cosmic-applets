use cosmic::{
    Element,
    app::{Core, Task},
    widget,
};
use std::process::Command;

fn main() -> cosmic::iced::Result {
    cosmic::applet::run::<LaunchHub>(())
}

enum Target {
    Applications,
    Launcher,
}
impl Target {
    fn endpoint(&self) -> (&'static str, &'static str) {
        match self {
            Self::Applications => ("CosmicAppLibrary", "cosmic-app-library"),
            Self::Launcher => ("CosmicLauncher", "cosmic-launcher"),
        }
    }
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
        let target = match message {
            Message::Applications => Target::Applications,
            Message::Launcher => Target::Launcher,
            Message::Surface(action) => {
                return cosmic::task::message(cosmic::Action::Surface(action));
            }
        };
        std::thread::spawn(move || {
            let (service, program) = target.endpoint();
            let destination = format!("com.system76.{service}");
            let path = format!("/com/system76/{service}");
            let result = Command::new("gdbus")
                .args([
                    "call",
                    "--session",
                    "--dest",
                    &destination,
                    "--object-path",
                    &path,
                    "--method",
                    "org.freedesktop.DbusActivation.Activate",
                    "{}",
                ])
                .output();
            if result.is_ok_and(|out| out.status.success()) {
                return;
            }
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
        let icon = soltros_cosmic_applets::icons::panel_icon("launch-hub", "applications-other");
        let size = applet.suggested_size(false).0;
        let (major, minor) = applet.suggested_padding(false);
        let padding = if applet.is_horizontal() {
            [minor, major]
        } else {
            [major, minor]
        };
        let face = widget::container(widget::icon(icon).size(size)).padding(padding);
        let area = widget::mouse_area(face)
            .interaction(cosmic::iced::mouse::Interaction::Pointer)
            .on_release(Message::Applications)
            .on_right_release(Message::Launcher)
            .on_middle_release(Message::Launcher);
        let tooltip = applet.applet_tooltip(
            area,
            "Click for Applications • Right or middle-click for Launcher",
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
    for button in [
        mouse::Button::Right,
        mouse::Button::Left,
        mouse::Button::Middle,
    ] {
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
        matches!(
            &actions[..],
            [Message::Launcher, Message::Applications, Message::Launcher]
        ),
        "{actions:?}"
    );
}
