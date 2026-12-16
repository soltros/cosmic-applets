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
    fn capabilities(&mut self, _: &Connection, _: &QueueHandle<Self>, _: Vec<WEnum<Capability>>) {}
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

pub fn list(target: Option<&str>) -> Result<Vec<super::Entry>, Box<dyn std::error::Error>> {
    let conn = Connection::connect_to_env()?;
    let (globals, mut queue) = registry_queue_init(&conn)?;
    let q = queue.handle();
    let registry = RegistryState::new(&globals);
    let seat: WlSeat = globals.bind(&q, 1..=7, ())?;
    let mut state = Desktop {
        manager: ToplevelManagerState::try_new(&registry, &q)
            .ok_or("Window management unavailable")?,
        info: ToplevelInfoState::try_new(&registry, &q).ok_or("Window list unavailable")?,
        workspaces: WorkspaceState::new(&registry, &q),
        registry,
    };
    for _ in 0..3 {
        queue.roundtrip(&mut state)?;
    }
    let mut rows = Vec::new();
    for w in state.info.toplevels() {
        if w.identifier.is_empty() {
            continue;
        }
        if Some(w.identifier.as_str()) == target {
            state
                .manager
                .manager
                .activate(w.cosmic_toplevel.as_ref().ok_or("Window closed")?, &seat);
            conn.flush()?;
            return Ok(vec![]);
        }
        let ws = w
            .workspace
            .iter()
            .filter_map(|h| state.workspaces.workspace_info(h))
            .map(|v| v.name.as_str())
            .collect::<Vec<_>>()
            .join(", ");
        rows.push(super::Entry {
            label: format!("{} · {}  {}", ws, w.app_id, w.title),
            actions: vec![("Focus".into(), vec![w.identifier.clone()])],
        });
    }
    if target.is_some() {
        return Err("Window closed".into());
    }
    rows.sort_by(|a, b| a.label.cmp(&b.label));
    Ok(rows)
}
