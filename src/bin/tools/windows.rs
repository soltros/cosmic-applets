use cosmic::cctk::{
    self,
    cosmic_protocols::toplevel_management::v1::client::zcosmic_toplevel_manager_v1::ZcosmicToplelevelManagementCapabilitiesV1 as Capability,
    sctk,
    toplevel_info::*,
    toplevel_management::*,
    wayland_client::{
        self, Connection, QueueHandle, WEnum, globals::registry_queue_init,
        protocol::wl_seat::WlSeat,
    },
    wayland_protocols::ext::foreign_toplevel_list::v1::client::ext_foreign_toplevel_handle_v1::ExtForeignToplevelHandleV1 as Handle,
    workspace::*,
};
use sctk::registry::{ProvidesRegistryState, RegistryState};

struct Desktop {
    capabilities: Vec<WEnum<Capability>>,
    registry: RegistryState,
    info: ToplevelInfoState,
    manager: ToplevelManagerState,
    workspaces: WorkspaceState,
}
impl ProvidesRegistryState for Desktop {
    fn registry(&mut self) -> &mut RegistryState {
        &mut self.registry
    }
    sctk::registry_handlers!();
}
impl WorkspaceHandler for Desktop {
    fn workspace_state(&mut self) -> &mut WorkspaceState {
        &mut self.workspaces
    }
    fn done(&mut self) {}
}
impl ToplevelManagerHandler for Desktop {
    fn toplevel_manager_state(&mut self) -> &mut ToplevelManagerState {
        &mut self.manager
    }
    fn capabilities(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        caps: Vec<WEnum<Capability>>,
    ) {
        self.capabilities = caps;
    }
}
impl ToplevelInfoHandler for Desktop {
    fn toplevel_info_state(&mut self) -> &mut ToplevelInfoState {
        &mut self.info
    }
    fn new_toplevel(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &Handle) {}
    fn update_toplevel(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &Handle) {}
    fn toplevel_closed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &Handle) {}
    fn info_done(&mut self, _: &Connection, _: &QueueHandle<Self>) {}
}
sctk::delegate_registry!(Desktop);
cctk::delegate_toplevel_info!(Desktop);
cctk::delegate_toplevel_manager!(Desktop);
cctk::delegate_workspace!(Desktop);
wayland_client::delegate_noop!(Desktop:ignore WlSeat);

use cosmic::cctk::cosmic_protocols::{
    toplevel_info::v1::client::zcosmic_toplevel_handle_v1::{State, ZcosmicToplevelHandleV1},
    toplevel_management::v1::client::zcosmic_toplevel_manager_v1::ZcosmicToplevelManagerV1,
};
use cosmic::iced::futures::channel::mpsc;
use std::os::{fd::FromRawFd, unix::net::UnixStream};

#[derive(Clone, Copy, Debug)]
pub enum Action {
    Minimize(bool),
    Maximize(bool),
    Fullscreen(bool),
    Close,
}

#[derive(Clone, Debug)]
pub struct Window {
    pub app: String,
    pub title: String,
    pub workspace: String,
    pub active: bool,
    pub actions: Vec<(&'static str, Action)>,
    handle: ZcosmicToplevelHandleV1,
    manager: ZcosmicToplevelManagerV1,
    seat: WlSeat,
    conn: Connection,
}

impl Window {
    pub fn same_window(&self, other: &Self) -> bool {
        self.handle == other.handle
    }

    pub fn apply(&self, action: Action) -> Result<(), String> {
        use wayland_client::Proxy;
        if !self.handle.is_alive() {
            return Err("Window closed".into());
        }
        match action {
            Action::Minimize(true) => self.manager.set_minimized(&self.handle),
            Action::Minimize(false) => self.manager.unset_minimized(&self.handle),
            Action::Maximize(true) => self.manager.set_maximized(&self.handle),
            Action::Maximize(false) => self.manager.unset_maximized(&self.handle),
            Action::Fullscreen(true) => self.manager.set_fullscreen(&self.handle, None),
            Action::Fullscreen(false) => self.manager.unset_fullscreen(&self.handle),
            Action::Close => self.manager.close(&self.handle),
        }
        self.conn.flush().map_err(|e| e.to_string())
    }

    pub fn focus(&self) -> Result<(), String> {
        use wayland_client::Proxy;
        if !self.handle.is_alive() {
            return Err("Window closed".into());
        }
        self.manager.activate(&self.handle, &self.seat);
        self.conn.flush().map_err(|e| e.to_string())
    }
}

pub fn subscribe() -> mpsc::UnboundedReceiver<super::Msg> {
    let (tx, rx) = mpsc::unbounded();
    std::thread::spawn(move || {
        if let Err(error) = watch(&tx) {
            eprintln!("COSMIC window tracking failed: {error}");
            let _ = tx.unbounded_send(super::Msg::Windows(Err(error.to_string())));
        }
    });
    rx
}

fn watch(tx: &mpsc::UnboundedSender<super::Msg>) -> Result<(), Box<dyn std::error::Error>> {
    // The panel's WAYLAND_SOCKET only hosts the applet surface. The panel
    // passes a separate compositor connection for X-HostWaylandDisplay.
    static HOST: std::sync::OnceLock<Result<Connection, String>> = std::sync::OnceLock::new();
    let conn = HOST
        .get_or_init(|| {
            match std::env::var("X_PRIVILEGED_WAYLAND_SOCKET") {
                Ok(value) => {
                    let fd = value.parse::<i32>().map_err(|e| e.to_string())?;
                    if fd < 3 {
                        return Err("Invalid compositor socket".into());
                    }
                    // SAFETY: the panel transfers this fd to the applet. OnceLock
                    // takes ownership exactly once and we use no token helper.
                    Connection::from_socket(unsafe { UnixStream::from_raw_fd(fd) })
                }
                Err(_) => Connection::connect_to_env(),
            }
            .map_err(|e| e.to_string())
        })
        .clone()?;
    let (globals, mut queue) = registry_queue_init(&conn)?;
    let q = queue.handle();
    let registry = RegistryState::new(&globals);
    let seat: WlSeat = globals.bind(&q, 1..=7, ())?;
    let mut state = Desktop {
        capabilities: vec![],
        manager: ToplevelManagerState::try_new(&registry, &q)
            .ok_or("Window management unavailable")?,
        info: ToplevelInfoState::try_new(&registry, &q).ok_or("Window list unavailable")?,
        workspaces: WorkspaceState::new(&registry, &q),
        registry,
    };
    for _ in 0..3 {
        queue.roundtrip(&mut state)?;
    }

    let mut initial = true;
    loop {
        let mut windows = Vec::new();
        for w in state.info.toplevels() {
            let handle = w
                .cosmic_toplevel
                .clone()
                .ok_or("COSMIC window controls unavailable")?;
            let workspace = w
                .workspace
                .iter()
                .filter_map(|h| state.workspaces.workspace_info(h))
                .map(|v| v.name.as_str())
                .collect::<Vec<_>>()
                .join(", ");
            let can = |cap| state.capabilities.contains(&WEnum::Value(cap));
            let mut actions = vec![];
            if can(Capability::Minimize) {
                let minimized = w.state.contains(&State::Minimized);
                actions.push((
                    if minimized { "Restore" } else { "Minimize" },
                    Action::Minimize(!minimized),
                ));
            }
            if can(Capability::Maximize) {
                let maximized = w.state.contains(&State::Maximized);
                actions.push((
                    if maximized { "Unmaximize" } else { "Maximize" },
                    Action::Maximize(!maximized),
                ));
            }
            if can(Capability::Fullscreen) {
                let fullscreen = w.state.contains(&State::Fullscreen);
                actions.push((
                    if fullscreen {
                        "Exit Fullscreen"
                    } else {
                        "Fullscreen"
                    },
                    Action::Fullscreen(!fullscreen),
                ));
            }
            if can(Capability::Close) {
                actions.push(("Close Window", Action::Close));
            }
            windows.push(Window {
                actions,
                app: w.app_id.clone(),
                title: w.title.clone(),
                workspace,
                active: w.state.contains(&State::Activated),
                handle,
                manager: state.manager.manager.clone(),
                seat: seat.clone(),
                conn: conn.clone(),
            });
        }
        if initial {
            println!(
                "COSMIC window tracking connected with {} windows",
                windows.len()
            );
            initial = false;
        }
        if tx.unbounded_send(super::Msg::Windows(Ok(windows))).is_err() {
            break;
        }
        queue.blocking_dispatch(&mut state)?;
    }
    Ok(())
}
