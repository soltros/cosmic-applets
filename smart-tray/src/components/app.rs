// Copyright 2023 System76 <info@system76.com>
// SPDX-License-Identifier: GPL-3.0-only

use cosmic::{
    Element, Task, app,
    applet::{
        cosmic_panel_config::PanelAnchor,
        token::subscription::{TokenRequest, TokenUpdate, activation_token_subscription},
    },
    cctk::sctk::reexports::calloop,
    iced::{
        self,
        Event::Mouse,
        Length, Subscription, event,
        mouse::{self, ScrollDelta},
        platform_specific::shell::commands::popup::destroy_popup,
        window,
    },
    scroll::{DiscreteScrollDelta, DiscreteScrollState},
    widget::{container, mouse_area},
};
use std::collections::BTreeMap;

use crate::{
    components::status_menu,
    subscriptions::{status_notifier_item::StatusNotifierItem, status_notifier_watcher},
};

#[derive(Clone, Debug)]
pub enum Msg {
    None,
    Activate(usize),
    Closed(window::Id),
    // XXX don't use index (unique window id? or I guess that's created and destroyed)
    StatusMenu((usize, status_menu::Msg)),
    StatusNotifier(status_notifier_watcher::Event),
    TogglePopup(usize),
    Hovered(Option<usize>),
    WheelScrolled(ScrollDelta),
    ToggleOverflow,
    Configure,
    Drag(String),
    DropBefore(String),
    SetPlace(Mode),
    CancelDrag,
    Applets,
    ToggleApplet(soltros_cosmic_applets::DrawerApplet),
    Cycle(String),
    Earlier(String),
    Token(TokenUpdate),
}

#[derive(Default)]
pub(crate) struct App {
    prefs: Preferences,
    configuring: bool,
    dragging: Option<String>,
    applets: Option<Vec<soltros_cosmic_applets::DrawerApplet>>,
    error: Option<String>,
    core: app::Core,
    connection: Option<zbus::Connection>,
    menus: BTreeMap<usize, status_menu::State>,
    open_menu: Option<usize>,
    max_menu_id: usize,
    popup: Option<window::Id>,
    overflow_popup: Option<window::Id>,
    hovered_menu: Option<usize>,
    scroll_states: BTreeMap<usize, DiscreteScrollState>,
    token_tx: Option<calloop::channel::Sender<TokenRequest>>,
}

impl App {
    fn next_menu_id(&mut self) -> usize {
        self.max_menu_id += 1;
        self.max_menu_id
    }

    fn next_popup_id(&mut self) -> window::Id {
        window::Id::unique()
    }

    fn resize_window(&self) -> app::Task<Msg> {
        let icon_size = self.core.applet.suggested_size(true).0 as u32
            + self.core.applet.suggested_padding(true).1 as u32 * 2;
        let n = self.limit() as u32 + 1;
        window::resize(
            self.core.main_window_id().unwrap(),
            if self.core.applet.is_horizontal() {
                iced::Size::new((icon_size * n) as f32, icon_size as f32)
            } else {
                iced::Size::new(icon_size as f32, (icon_size * n) as f32)
            },
        )
    }

    fn ordered(&self) -> Vec<usize> {
        let mut ids: Vec<_> = self.menus.keys().copied().collect();
        ids.sort_by_key(|id| {
            let m = &self.menus[id];
            let key = &m.item.key;
            (
                self.prefs.mode(key).place(m.attention),
                self.prefs
                    .order
                    .iter()
                    .position(|k| k == key)
                    .unwrap_or(usize::MAX),
            )
        });
        ids
    }
    fn limit(&self) -> usize {
        let n = self
            .menus
            .values()
            .filter(|m| self.prefs.mode(&m.item.key).place(m.attention) == 0)
            .count();
        let a = &self.core.applet;
        let size = a.suggested_size(true).0 + 2 * a.suggested_padding(true).1;
        a.suggested_bounds.as_ref().map_or(n, |r| {
            let length = if a.is_horizontal() { r.width } else { r.height };
            n.min((length as usize / usize::from(size.max(1))).saturating_sub(1))
        })
    }
    fn icon(&self, id: usize) -> Element<'_, Msg> {
        mouse_area(
            menu_icon_button(&self.core.applet, &self.menus[&id]).on_press(Msg::Activate(id)),
        )
        .on_right_press(Msg::TogglePopup(id))
        .on_enter(Msg::Hovered(Some(id)))
        .on_exit(Msg::Hovered(None))
        .into()
    }
    fn view_overflow_popup(&self) -> Element<'_, Msg> {
        use cosmic::widget::{self, button, text};
        let mut body = widget::column([]).spacing(10).padding(14).width(340);
        let ids = self.ordered();
        if let Some(items) = &self.applets {
            body = body
                .push(button::text("‹ Back to tray").on_press(Msg::Applets))
                .push(text::heading("Panel and dock applets"));
            if let Some(err) = &self.error {
                body = body.push(text(err.as_str()));
            }
            for item in items
                .iter()
                .filter(|i| i.id != "io.github.soltros.CosmicSmartTray")
            {
                body = body.push(
                    widget::row([])
                        .spacing(6)
                        .push(
                            container(text(format!(
                                "{} · {} · {}",
                                item.name, item.profile, item.area
                            )))
                            .width(Length::Fill),
                        )
                        .push(
                            button::standard(if item.visible { "Hide" } else { "Restore" })
                                .on_press(Msg::ToggleApplet(item.clone())),
                        ),
                );
            }
        } else if self.configuring {
            body = body
                .push(text::heading("Tray visibility"))
                .push(text(
                    "Drag a name onto another to insert before it, or onto a mode below.",
                ))
                .push(
                    widget::row(
                        [Mode::Panel, Mode::Drawer, Mode::Auto, Mode::Disabled]
                            .into_iter()
                            .map(|mode| {
                                mouse_area(container(text(mode.label())).padding(5))
                                    .on_release(Msg::SetPlace(mode))
                                    .into()
                            }),
                    )
                    .spacing(5),
                );
            for id in ids {
                let m = &self.menus[&id];
                let key = &m.item.key;
                body = body.push(
                    widget::row([])
                        .spacing(5)
                        .push(button::text("↑").on_press(Msg::Earlier(key.clone())))
                        .push(
                            mouse_area(
                                container(text(if self.dragging.as_ref() == Some(key) {
                                    format!("→ {key}")
                                } else {
                                    format!("⠿ {key}")
                                }))
                                .padding(5)
                                .width(Length::Fill),
                            )
                            .on_press(Msg::Drag(key.clone()))
                            .on_release(Msg::DropBefore(key.clone())),
                        )
                        .push(
                            button::standard(self.prefs.mode(key).label())
                                .on_press(Msg::Cycle(key.clone())),
                        ),
                );
            }
            if let Some(err) = &self.error {
                body = body.push(text(err.clone()));
            }
            body = body.push(button::suggested("Done").on_press(Msg::Configure));
        } else {
            let hidden: Vec<_> = ids
                .into_iter()
                .skip(self.limit())
                .filter(|i| self.prefs.mode(&self.menus[i].item.key) != Mode::Disabled)
                .collect();
            body = body.push(text::heading("Hidden icons"));
            if hidden.is_empty() {
                body = body.push(text("No hidden icons"));
            }
            for row in hidden.chunks(6) {
                body = body.push(iced::widget::row(row.iter().map(|id| self.icon(*id))).spacing(6));
            }
            if let Some(m) = self.hovered_menu.and_then(|i| self.menus.get(&i)) {
                body = body.push(text(if m.item.title.is_empty() {
                    m.item.key.clone()
                } else {
                    m.item.title.clone()
                }));
            }
            body = body.push(
                widget::row([])
                    .spacing(6)
                    .push(button::standard("Configure tray").on_press(Msg::Configure))
                    .push(button::standard("Applets").on_press(Msg::Applets)),
            );
        }
        self.core
            .applet
            .popup_container(container(widget::scrollable(body)).max_height(460))
            .into()
    }
}

#[derive(Default, serde::Deserialize, serde::Serialize)]
struct Preferences {
    modes: BTreeMap<String, Mode>,
    order: Vec<String>,
}
#[derive(Default, Debug, Clone, Copy, PartialEq, serde::Deserialize, serde::Serialize)]
pub(crate) enum Mode {
    #[default]
    Auto,
    Panel,
    Drawer,
    Disabled,
}
impl Mode {
    fn label(self) -> &'static str {
        match self {
            Self::Auto => "Auto",
            Self::Panel => "Panel",
            Self::Drawer => "Drawer",
            Self::Disabled => "Disabled",
        }
    }
    fn place(self, attention: bool) -> u8 {
        match self {
            Self::Panel => 0,
            Self::Auto if attention => 0,
            Self::Disabled => 2,
            _ => 1,
        }
    }
    fn next(self) -> Self {
        match self {
            Self::Auto => Self::Panel,
            Self::Panel => Self::Drawer,
            Self::Drawer => Self::Disabled,
            Self::Disabled => Self::Auto,
        }
    }
}
impl Preferences {
    fn move_before(&mut self, key: String, target: &str) {
        if key == target || !self.order.iter().any(|s| s == target) {
            return;
        }
        self.order.retain(|s| s != &key);
        if let Some(i) = self.order.iter().position(|s| s == target) {
            self.order.insert(i, key);
        }
    }

    fn mode(&self, key: &str) -> Mode {
        self.modes.get(key).copied().unwrap_or_default()
    }
    fn save(&self) -> std::io::Result<()> {
        let path = path();
        std::fs::create_dir_all(path.parent().unwrap())?;
        let tmp = path.with_extension(format!("tmp-{}", std::process::id()));
        std::fs::write(&tmp, serde_json::to_vec_pretty(self)?)?;
        std::fs::rename(tmp, path)
    }
}
fn path() -> std::path::PathBuf {
    std::env::var_os("XDG_CONFIG_HOME")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| {
            std::path::PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".config")
        })
        .join("cosmic-applets/tray.json")
}
fn load() -> Preferences {
    std::fs::read(path())
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default()
}

impl cosmic::Application for App {
    type Message = Msg;
    type Executor = cosmic::SingleThreadExecutor;
    type Flags = ();
    const APP_ID: &'static str = "io.github.soltros.CosmicSmartTray";

    fn init(core: app::Core, _flags: ()) -> (Self, app::Task<Msg>) {
        (
            Self {
                prefs: load(),
                core,
                ..Self::default()
            },
            Task::none(),
        )
    }

    fn core(&self) -> &app::Core {
        &self.core
    }

    fn core_mut(&mut self) -> &mut app::Core {
        &mut self.core
    }

    fn style(&self) -> Option<iced::theme::Style> {
        Some(cosmic::applet::style())
    }

    fn update(&mut self, message: Msg) -> app::Task<Msg> {
        match message {
            Msg::None => Task::none(),
            Msg::Applets => {
                self.error = None;
                self.applets = if self.applets.is_some() {
                    None
                } else {
                    Some(soltros_cosmic_applets::drawer_applets())
                };
                Task::none()
            }
            Msg::ToggleApplet(item) => {
                self.error = soltros_cosmic_applets::set_drawer_applet(
                    &item.profile,
                    &item.area,
                    &item.id,
                    !item.visible,
                )
                .err();
                self.applets = Some(soltros_cosmic_applets::drawer_applets());
                Task::none()
            }
            Msg::Drag(key) => {
                self.dragging = Some(key);
                Task::none()
            }
            Msg::CancelDrag => {
                self.dragging = None;
                Task::none()
            }
            Msg::SetPlace(mode) => {
                if let Some(key) = self.dragging.take() {
                    self.prefs.modes.insert(key, mode);
                    self.error = self.prefs.save().err().map(|e| e.to_string());
                    return self.resize_window();
                }
                Task::none()
            }
            Msg::DropBefore(target) => {
                if let Some(key) = self.dragging.take().filter(|k| k != &target) {
                    for id in self.ordered() {
                        let k = &self.menus[&id].item.key;
                        if !self.prefs.order.contains(k) {
                            self.prefs.order.push(k.clone());
                        }
                    }
                    let place = |k: &str| {
                        self.prefs
                            .mode(k)
                            .place(self.menus.values().any(|m| m.item.key == k && m.attention))
                    };
                    if place(&key) != place(&target) {
                        let mode = match place(&target) {
                            0 => Mode::Panel,
                            1 => Mode::Drawer,
                            _ => Mode::Disabled,
                        };
                        self.prefs.modes.insert(key.clone(), mode);
                    }
                    self.prefs.move_before(key, &target);
                    self.error = self.prefs.save().err().map(|e| e.to_string());
                    return self.resize_window();
                }
                Task::none()
            }
            Msg::Configure => {
                self.dragging = None;
                self.configuring = !self.configuring;
                Task::none()
            }
            Msg::Cycle(key) => {
                self.prefs
                    .modes
                    .insert(key.clone(), self.prefs.mode(&key).next());
                self.error = self.prefs.save().err().map(|e| e.to_string());
                self.resize_window()
            }
            Msg::Earlier(key) => {
                for id in self.ordered() {
                    let k = &self.menus[&id].item.key;
                    if !self.prefs.order.contains(k) {
                        self.prefs.order.push(k.clone());
                    }
                }
                if let Some(i) = self.prefs.order.iter().position(|k| k == &key) {
                    if let Some(j) = (0..i).rev().find(|j| {
                        self.menus.values().any(|m| {
                            m.item.key == self.prefs.order[*j]
                                && self.prefs.mode(&m.item.key).place(m.attention)
                                    == self.prefs.mode(&key).place(m.attention)
                        })
                    }) {
                        self.prefs.order.swap(i, j);
                    }
                }
                self.error = self.prefs.save().err().map(|e| e.to_string());
                Task::none()
            }
            Msg::Activate(id) => {
                if let Some(token_tx) = self.token_tx.as_ref() {
                    let _ = token_tx.send(TokenRequest {
                        app_id: Self::APP_ID.to_string(),
                        exec: format!("activate:{}", id),
                    });
                } else {
                    if let Some(menu) = self.menus.get(&id) {
                        return activate(id, &menu.item, None);
                    }
                }
                Task::none()
            }
            Msg::Closed(surface) => {
                if self.overflow_popup == Some(surface) {
                    self.overflow_popup = None;
                    self.configuring = false;
                    self.dragging = None;
                    self.applets = None;
                }
                if self.popup == Some(surface) {
                    self.popup = None;
                    self.open_menu = None;
                }
                Task::none()
            }
            Msg::StatusMenu((id, msg)) => match self.menus.get_mut(&id) {
                Some(state) => {
                    let task = state
                        .update(msg, id, self.token_tx.as_ref())
                        .map(move |msg| cosmic::action::app(Msg::StatusMenu((id, msg))));
                    Task::batch([task, self.resize_window()])
                }
                None => Task::none(),
            },
            Msg::StatusNotifier(event) => match event {
                status_notifier_watcher::Event::Connected(connection) => {
                    self.connection = Some(connection);
                    Task::none()
                }
                status_notifier_watcher::Event::Registered(name) => {
                    let (state, cmd) = status_menu::State::new(name);
                    if let Some((id, m)) = self
                        .menus
                        .iter_mut()
                        .find(|(_, prev_state)| prev_state.name() == state.name())
                    {
                        *m = state;
                        let id = *id;
                        return cmd.map(move |msg| cosmic::action::app(Msg::StatusMenu((id, msg))));
                    }
                    let id = self.next_menu_id();
                    self.menus.insert(id, state);
                    app::Task::batch([
                        self.resize_window(),
                        cmd.map(move |msg| cosmic::action::app(Msg::StatusMenu((id, msg)))),
                    ])
                }
                status_notifier_watcher::Event::Unregistered(name) => {
                    if let Some((id, _)) = self.menus.iter().find(|(_id, menu)| menu.name() == name)
                    {
                        let id = *id;
                        self.menus.remove(&id);
                        self.scroll_states.remove(&id);
                        if self.open_menu == Some(id) {
                            self.open_menu = None;
                            if let Some(popup_id) = self.popup {
                                return destroy_popup(popup_id);
                            }
                        }
                    }
                    self.resize_window()
                }
                status_notifier_watcher::Event::Error(err) => {
                    eprintln!("Status notifier error: {err}");
                    Task::none()
                }
            },
            Msg::TogglePopup(id) => {
                if !self.menus.contains_key(&id) {
                    return Task::none();
                }
                self.open_menu = if self.open_menu.is_none() {
                    Some(id)
                } else {
                    None
                };
                if self.open_menu.is_some() {
                    self.menus[&id].opened();

                    let mut cmds = Vec::new();
                    if let Some(popup_id) = self.popup.take() {
                        cmds.push(destroy_popup(popup_id));
                    }

                    let popup_task =
                        cosmic::surface::surface_task(cosmic::surface::action::app_popup(
                            |_| Default::default(),
                            move |app: &mut Self| {
                                let popup_id = app.next_popup_id();
                                let i = app.ordered().iter().position(|&i| i == id).unwrap_or(0);
                                let (i, parent) = if i >= app.limit() {
                                    (
                                        (i - app.limit()) % 6,
                                        app.overflow_popup
                                            .unwrap_or(app.core.main_window_id().unwrap()),
                                    )
                                } else {
                                    (i, app.core.main_window_id().unwrap())
                                };
                                let mut popup_settings = app
                                    .core
                                    .applet
                                    .get_popup_settings(parent, popup_id, None, None, None);
                                app.popup = Some(popup_id);

                                if matches!(
                                    app.core.applet.anchor,
                                    PanelAnchor::Left | PanelAnchor::Right
                                ) {
                                    let suggested_size = app.core.applet.suggested_size(false).1
                                        + 2 * app.core.applet.suggested_padding(false).1;
                                    popup_settings.positioner.anchor_rect.y =
                                        i as i32 * suggested_size as i32;
                                } else {
                                    let suggested_size = app.core.applet.suggested_size(false).0
                                        + 2 * app.core.applet.suggested_padding(false).1;
                                    popup_settings.positioner.anchor_rect.x =
                                        i as i32 * suggested_size as i32;
                                }
                                popup_settings
                            },
                            None,
                        ));
                    cmds.push(popup_task);
                    return app::Task::batch(cmds);
                } else if let Some(popup_id) = self.popup {
                    self.menus[&id].closed();

                    return destroy_popup(popup_id);
                }
                Task::none()
            }
            Msg::Token(u) => match u {
                TokenUpdate::Init(tx) => {
                    self.token_tx = Some(tx);
                    Task::none()
                }
                TokenUpdate::Finished => {
                    self.token_tx = None;
                    Task::none()
                }
                TokenUpdate::ActivationToken { token, exec: id } => {
                    if let Some(id_str) = id.strip_prefix("activate:") {
                        if let Ok(real_id) = id_str.parse::<usize>()
                            && let Some(menu) = self.menus.get(&real_id)
                        {
                            return activate(real_id, &menu.item, token.clone());
                        }
                        return Task::none();
                    }
                    if let Some(((state, id), token)) = str::parse(&id)
                        .ok()
                        .and_then(|id: usize| self.menus.get_mut(&id).map(|m| (m, id)))
                        .zip(token)
                    {
                        return state
                            .update(
                                status_menu::Msg::ClickToken(token),
                                id,
                                self.token_tx.as_ref(),
                            )
                            .map(move |msg| cosmic::action::app(Msg::StatusMenu((id, msg))));
                    }
                    Task::none()
                }
            },
            Msg::Hovered(id) => {
                self.hovered_menu = id;
                Task::none()
            }
            Msg::WheelScrolled(delta) => {
                let Some(id) = self.hovered_menu else {
                    return Task::none();
                };
                let discrete_delta = self.scroll_states.entry(id).or_default().update(delta);
                let Some((delta, orientation)) = discrete_scroll_delta(discrete_delta) else {
                    return Task::none();
                };
                let Some(menu) = self.menus.get(&id) else {
                    return Task::none();
                };
                scroll(id, menu.item.item_proxy().clone(), delta, orientation)
            }
            Msg::ToggleOverflow => {
                if let Some(popup_id) = self.overflow_popup.take() {
                    self.popup = None;
                    self.open_menu = None;
                    destroy_popup(popup_id)
                } else {
                    let overflow_index = self.limit();
                    self.configuring = false;
                    self.dragging = None;
                    self.applets = None;
                    // If we don't have an overflow, create it
                    cosmic::surface::surface_task(cosmic::surface::action::app_popup(
                        |_| Default::default(),
                        move |app: &mut Self| {
                            let popup_id = app.next_popup_id();
                            let mut popup_settings = app.core.applet.get_popup_settings(
                                app.core.main_window_id().unwrap(),
                                popup_id,
                                None,
                                None,
                                None,
                            );
                            popup_settings.close_with_children = false;

                            if matches!(
                                app.core.applet.anchor,
                                PanelAnchor::Left | PanelAnchor::Right
                            ) {
                                let suggested_size = app.core.applet.suggested_size(true).1
                                    + 2 * app.core.applet.suggested_padding(true).1;
                                popup_settings.positioner.anchor_rect.y =
                                    overflow_index as i32 * suggested_size as i32;
                            } else {
                                let suggested_size = app.core.applet.suggested_size(true).0
                                    + 2 * app.core.applet.suggested_padding(true).0;
                                popup_settings.positioner.anchor_rect.x =
                                    overflow_index as i32 * suggested_size as i32;
                            }

                            app.overflow_popup = Some(popup_id);
                            popup_settings
                        },
                        None,
                    ))
                }
            }
        }
    }

    fn on_applet_settings(&mut self) -> app::Task<Msg> {
        self.resize_window()
    }

    fn subscription(&self) -> Subscription<Msg> {
        let mut subscriptions = Vec::new();

        subscriptions.push(status_notifier_watcher::subscription().map(Msg::StatusNotifier));

        for (id, menu) in &self.menus {
            let is_open = self.open_menu == Some(*id);
            subscriptions.push(menu.subscription(is_open).with(*id).map(Msg::StatusMenu));
        }
        subscriptions.push(activation_token_subscription(0).map(Msg::Token));
        subscriptions.push(event::listen_with(|e, status, _| match (e, status) {
            (Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)), event::Status::Ignored) => {
                Some(Msg::CancelDrag)
            }
            (Mouse(mouse::Event::WheelScrolled { delta }), event::Status::Ignored) => {
                Some(Msg::WheelScrolled(delta))
            }
            _ => None,
        }));

        iced::Subscription::batch(subscriptions)
    }

    fn view(&self) -> cosmic::Element<'_, Msg> {
        let a = &self.core.applet;
        let arrow = a
            .icon_button(match a.anchor {
                PanelAnchor::Bottom => "go-up-symbolic",
                PanelAnchor::Left => "go-next-symbolic",
                PanelAnchor::Right => "go-previous-symbolic",
                PanelAnchor::Top => "go-down-symbolic",
            })
            .on_press(Msg::ToggleOverflow);
        let children = self
            .ordered()
            .into_iter()
            .take(self.limit())
            .map(|id| self.icon(id))
            .chain(std::iter::once(arrow.into()));
        let content: Element<'_, Msg> = if a.is_horizontal() {
            iced::widget::row(children).into()
        } else {
            iced::widget::column(children).into()
        };
        a.autosize_window(content).into()
    }
    fn view_window(&self, surface: window::Id) -> cosmic::Element<'_, Msg> {
        if self
            .overflow_popup
            .as_ref()
            .is_some_and(|id| *id == surface)
        {
            return self.view_overflow_popup();
        }

        let theme = self.core.system_theme();
        let cosmic = theme.cosmic();
        let corners = cosmic.corner_radii;
        let pad = corners.radius_m[0];
        match self.open_menu {
            Some(id) => match self.menus.get(&id) {
                Some(menu) => self
                    .core
                    .applet
                    .popup_container(
                        container(menu.popup_view().map(move |msg| Msg::StatusMenu((id, msg))))
                            .padding([pad, 0.]),
                    )
                    .into(),
                None => iced::widget::text("").into(),
            },
            None => iced::widget::text("").into(),
        }
    }

    fn on_close_requested(&self, id: window::Id) -> Option<Msg> {
        Some(Msg::Closed(id))
    }
}

fn activate(
    id: usize,
    item: &StatusNotifierItem,
    activation_token: Option<String>,
) -> Task<cosmic::Action<Msg>> {
    if item.is_menu() {
        return Task::done(cosmic::action::app(Msg::TogglePopup(id)));
    }
    let item_proxy = item.item_proxy().clone();
    Task::future(async move {
        if let Some(t) = activation_token {
            match item_proxy.provide_xdg_activation_token(t).await {
                Ok(_) => {
                    tracing::debug!("Token provided successfully to {}", id)
                }
                Err(e) => tracing::error!("Failed to provide token to {}: {}", id, e),
            }
        }
        match item_proxy.activate(0, 0).await {
            Ok(_) => cosmic::action::app(Msg::None),
            Err(err) => {
                tracing::error!("Activate failed: {}", err);
                cosmic::action::app(Msg::TogglePopup(id))
            }
        }
    })
}

fn scroll(
    id: usize,
    item_proxy: crate::subscriptions::status_notifier_item::StatusNotifierItemProxy<'static>,
    delta: i32,
    orientation: &'static str,
) -> Task<cosmic::Action<Msg>> {
    Task::future(async move {
        match item_proxy.scroll(delta, orientation).await {
            Ok(_) => cosmic::action::app(Msg::None),
            Err(err) => {
                tracing::error!("Scroll failed for {}: {}", id, err);
                cosmic::action::app(Msg::None)
            }
        }
    })
}

fn discrete_scroll_delta(delta: DiscreteScrollDelta) -> Option<(i32, &'static str)> {
    if delta.y != 0 {
        Some((delta.y as i32, "vertical"))
    } else if delta.x != 0 {
        Some((delta.x as i32, "horizontal"))
    } else {
        None
    }
}

fn menu_icon_button<'a>(
    applet: &'a cosmic::applet::Context,
    menu: &'a status_menu::State,
) -> cosmic::widget::Button<'a, Msg> {
    let icon = menu.icon_handle().clone();

    let suggested = applet.suggested_size(true);
    let padding = applet.suggested_padding(true).1;
    // let (major_padding, applet_padding_minor_axis) = applet.suggested_padding(true);
    // let (horizontal_padding, vertical_padding) = if applet.is_horizontal() {
    //     (major_padding, applet_padding_minor_axis)
    // } else {
    //     (applet_padding_minor_axis, major_padding)
    // };
    let symbolic = icon.symbolic;

    cosmic::widget::button::custom(
        cosmic::widget::layer_container(
            cosmic::widget::icon(icon)
                .class(if symbolic {
                    cosmic::theme::Svg::Custom(std::rc::Rc::new(|theme| {
                        cosmic::iced::widget::svg::Style {
                            color: Some(theme.cosmic().background(theme.transparent).on.into()),
                        }
                    }))
                } else {
                    cosmic::theme::Svg::default()
                })
                .width(Length::Fixed(suggested.0 as f32))
                .height(Length::Fixed(suggested.1 as f32)),
        )
        .center(Length::Fill),
    )
    .width(Length::Fixed((suggested.0 + 2 * padding) as f32))
    .height(Length::Fixed((suggested.1 + 2 * padding) as f32))
    .class(cosmic::theme::Button::AppletIcon)
}

pub fn main() -> iced::Result {
    cosmic::applet::run::<App>(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn discrete_scroll_prefers_vertical_delta() {
        assert_eq!(
            discrete_scroll_delta(cosmic::scroll::DiscreteScrollDelta { x: 4, y: -2 }),
            Some((-2, "vertical"))
        );
    }

    #[test]
    fn discrete_scroll_uses_horizontal_delta_when_vertical_is_zero() {
        assert_eq!(
            discrete_scroll_delta(cosmic::scroll::DiscreteScrollDelta { x: 3, y: 0 }),
            Some((3, "horizontal"))
        );
    }

    #[test]
    fn discrete_scroll_ignores_zero_delta() {
        assert_eq!(
            discrete_scroll_delta(cosmic::scroll::DiscreteScrollDelta { x: 0, y: 0 }),
            None
        );
    }

    #[test]
    fn pixel_scroll_accumulates_before_emitting_discrete_delta() {
        let mut state = cosmic::scroll::DiscreteScrollState::default();

        let first = state.update(ScrollDelta::Pixels { x: 0.0, y: 12.0 });
        assert_eq!(discrete_scroll_delta(first), None);

        let second = state.update(ScrollDelta::Pixels { x: 0.0, y: 12.0 });
        assert_eq!(discrete_scroll_delta(second), Some((1, "vertical")));
    }
}

#[test]
fn visibility_and_order_survive_restart() {
    let mut p = Preferences::default();
    assert_eq!(p.mode("new").place(false), 1);
    assert_eq!(p.mode("new").place(true), 0);
    p.order = vec!["chat".into(), "sync".into()];
    p.modes.insert("chat".into(), Mode::Drawer);
    p.modes.insert("sync".into(), Mode::Panel);
    let loaded: Preferences = serde_json::from_slice(&serde_json::to_vec(&p).unwrap()).unwrap();
    assert_eq!(loaded.order, p.order);
    assert_eq!(loaded.mode("chat").place(true), 1);
    assert_eq!(loaded.mode("sync").place(false), 0);
    assert_eq!(Mode::Disabled.place(true), 2);
}

#[test]
fn moving_before_preserves_other_items() {
    let mut p = Preferences {
        order: vec!["a".into(), "b".into(), "c".into()],
        ..Default::default()
    };
    p.move_before("c".into(), "a");
    assert_eq!(p.order, ["c", "a", "b"]);
    p.move_before("c".into(), "b");
    p.move_before("a".into(), "missing");
    p.move_before("b".into(), "b");
    assert_eq!(p.order, ["a", "c", "b"]);
}

#[test]
fn pointer_release_reaches_destination() {
    use cosmic::{
        Renderer,
        iced::{
            core::{Event, Font, Point, Size, clipboard},
            runtime::UserInterface,
        },
    };
    let rows: Element<'_, Msg> = iced::widget::column(["first", "second"].into_iter().map(|key| {
        mouse_area(container(cosmic::widget::text(key)).width(150).height(40))
            .on_press(Msg::Drag(key.into()))
            .on_release(Msg::DropBefore(key.into()))
            .into()
    }))
    .into();
    let mut renderer = Renderer::new(Font::DEFAULT, 14.0.into());
    let mut ui = UserInterface::build(
        rows,
        Size::new(150., 80.),
        Default::default(),
        &mut renderer,
    );
    let mut actions = vec![];
    for (y, event) in [
        (12., mouse::Event::ButtonPressed(mouse::Button::Left)),
        (52., mouse::Event::ButtonReleased(mouse::Button::Left)),
    ] {
        let _ = ui.update(
            &[Event::Mouse(event)],
            mouse::Cursor::Available(Point::new(15., y)),
            &mut renderer,
            &mut clipboard::Null,
            &mut actions,
        );
    }
    assert!(
        matches!(&actions[..],[Msg::Drag(a),Msg::DropBefore(b)] if a=="first" && b=="second"),
        "{actions:?}"
    );
}
