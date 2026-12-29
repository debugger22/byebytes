//! The icon in the menu bar or tray, and its menu.

use crate::{Event, View, window::Window};
use std::sync::mpsc::Sender;

const OPEN: &str = "Open Byebytes";
const LOOK: &str = "Look again now";
const QUIT: &str = "Quit Byebytes";

/// The icon, as red, green, blue and opacity.
fn icon() -> Result<(Vec<u8>, u32, u32), String> {
    let file = std::io::Cursor::new(include_bytes!("../../../assets/icons/tray@2x.png"));
    let mut reader = png::Decoder::new(file).read_info().map_err(|e| e.to_string())?;
    let mut data = vec![0; reader.output_buffer_size().ok_or("the icon is too large")?];
    let info = reader.next_frame(&mut data).map_err(|e| e.to_string())?;
    data.truncate(info.buffer_size());
    Ok((data, info.width, info.height))
}

#[cfg(target_os = "linux")]
mod system {
    use super::{Event, LOOK, OPEN, QUIT, Sender, View, Window, icon};
    use ksni::{MenuItem, blocking::TrayMethods, menu::StandardItem};

    struct Tray {
        view: View,
        send: Sender<Event>,
        window: Option<Window>,
        icon: ksni::Icon,
    }

    impl ksni::Tray for Tray {
        // The menu is all there is, so a click opens it too.
        const MENU_ON_ACTIVATE: bool = true;

        fn id(&self) -> String {
            "byebytes".into()
        }

        fn title(&self) -> String {
            "Byebytes".into()
        }

        fn icon_pixmap(&self) -> Vec<ksni::Icon> {
            vec![self.icon.clone()]
        }

        fn menu(&self) -> Vec<MenuItem<Self>> {
            let text = |label: &str| MenuItem::from(StandardItem { label: label.into(), enabled: false, ..Default::default() });
            let button = |label: &str, press: fn(&mut Self, Option<String>)| {
                MenuItem::from(StandardItem { label: label.into(), activate: Box::new(press), ..Default::default() })
            };
            let mut menu = vec![text(&self.view.free)];
            if let Some(offer) = &self.view.offer {
                menu.push(button(offer, |t, _| drop(t.send.send(Event::Clean))));
            }
            if self.window.is_some() {
                menu.push(button(OPEN, |t, _| t.window.iter().for_each(Window::open)));
            }
            if let Some(newer) = &self.view.newer {
                menu.push(button(newer, |t, _| drop(t.send.send(Event::Update))));
            }
            menu.extend([MenuItem::Separator, text(&self.view.next), button(LOOK, |t, _| drop(t.send.send(Event::Scan))), MenuItem::Separator]);
            menu.push(button(QUIT, |_, _| std::process::exit(0)));
            menu
        }
    }

    pub fn run(send: Sender<Event>, window: Option<Window>, work: impl FnOnce(Box<dyn FnMut(View)>) + Send + 'static) -> Result<(), String> {
        let (mut data, width, height) = icon()?;
        // This desktop standard wants opacity first.
        data.as_chunks_mut::<4>().0.iter_mut().for_each(|p| p.rotate_right(1));
        let tray = Tray { view: View::default(), send, window, icon: ksni::Icon { width: width as i32, height: height as i32, data } };
        // Some desktops, such as plain GNOME, have no tray, and a server has no desktop at all. The
        // agent works without one.
        let handle = tray.assume_sni_available(true).spawn().ok();
        work(Box::new(move |view| {
            if let Some(handle) = &handle {
                handle.update(|t| t.view = view);
            }
        }));
        Ok(())
    }
}

#[cfg(not(target_os = "linux"))]
mod system {
    use super::{Event, LOOK, OPEN, QUIT, Sender, View, Window, icon};
    use crate::window::{Panel, Place};
    use tao::{
        event::{Event as Happened, StartCause},
        event_loop::{ControlFlow, EventLoopBuilder, EventLoopWindowTarget},
    };
    use tray_icon::{
        Icon, MouseButton, MouseButtonState, Rect, TrayIcon, TrayIconBuilder, TrayIconEvent,
        menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem},
    };

    enum Message {
        Show(View),
        Pressed(MenuEvent),
        /// The icon was clicked, and is here.
        Clicked(Rect),
        /// The mouse is over the icon, or no longer.
        Over(bool),
    }

    /// Which screen the icon is on, and where on it.
    fn place(icon: Rect, target: &EventLoopWindowTarget<Message>) -> Option<Place> {
        // Windows measures all screens in pixels.
        #[cfg(windows)]
        let screen = target.monitor_from_point(icon.position.x + f64::from(icon.size.width) / 2.0, icon.position.y + f64::from(icon.size.height) / 2.0)?;
        // The Mac measures them in points, and the icon's place was multiplied by the scale of a
        // screen that is not known yet. The mouse is on the icon, and its place was multiplied by
        // the scale of the first screen.
        #[cfg(target_os = "macos")]
        let screen = {
            let mouse = target.cursor_position().ok()?.to_logical::<f64>(target.primary_monitor()?.scale_factor());
            target.monitor_from_point(mouse.x, mouse.y)?
        };
        #[cfg(target_os = "macos")]
        let id = u64::from(tao::platform::macos::MonitorHandleExtMacOS::native_id(&screen));
        #[cfg(windows)]
        let id = tao::platform::windows::MonitorHandleExtWindows::hmonitor(&screen) as u64;
        let (scale, corner) = (screen.scale_factor(), screen.position());
        Some(Place {
            screen: id,
            x: (icon.position.x - f64::from(corner.x)) / scale,
            y: (icon.position.y - f64::from(corner.y)) / scale,
            width: f64::from(icon.size.width) / scale,
            height: f64::from(icon.size.height) / scale,
        })
    }

    struct Parts {
        tray: TrayIcon,
        menu: Menu,
        free: MenuItem,
        offer: MenuItem,
        offer_shown: bool,
        next: MenuItem,
        newer: MenuItem,
        newer_shown: bool,
    }

    impl Parts {
        fn new(has_window: bool) -> Result<Self, String> {
            let (data, width, height) = icon()?;
            let icon = Icon::from_rgba(data, width, height).map_err(|e| e.to_string())?;
            let (free, next) = (MenuItem::with_id("free", "Byebytes", false, None), MenuItem::with_id("next", "Starting", false, None));
            let offer = MenuItem::with_id("clean", "Clean", true, None);
            let newer = MenuItem::with_id("update", "Update", true, None);
            let menu = Menu::new();
            let look = MenuItem::with_id("look", LOOK, true, None);
            let quit = MenuItem::with_id("quit", QUIT, true, None);
            let open = MenuItem::with_id("open", OPEN, true, None);
            menu.append(&free).map_err(|e| e.to_string())?;
            if has_window {
                menu.append(&open).map_err(|e| e.to_string())?;
            }
            menu.append_items(&[&PredefinedMenuItem::separator(), &next, &look, &PredefinedMenuItem::separator(), &quit]).map_err(|e| e.to_string())?;
            let builder = TrayIconBuilder::new().with_tooltip("Byebytes").with_menu(Box::new(menu.clone()));

            // Only macOS recolours a one-colour icon to suit the menu bar.
            #[cfg(target_os = "macos")]
            let builder = builder.with_icon_templated(icon);
            #[cfg(not(target_os = "macos"))]
            let builder = builder.with_icon(icon);
            let tray = builder.build().map_err(|e| e.to_string())?;
            Ok(Self { tray, menu, free, offer, offer_shown: false, next, newer, newer_shown: false })
        }

        /// A click opens the panel, and a right click the menu. But VoiceOver presses the icon
        /// without a mouse, and the library tells nobody. Then it has to be the menu.
        fn click_opens_panel(&self, yes: bool) {
            self.tray.set_show_menu_on_left_click(!yes);
        }

        fn show(&mut self, view: &View) {
            self.free.set_text(&view.free);
            self.next.set_text(&view.next);
            if let Some(text) = &view.offer {
                self.offer.set_text(text);
            }
            if view.offer.is_some() != self.offer_shown {
                let changed = if view.offer.is_some() { self.menu.insert(&self.offer, 1) } else { self.menu.remove(&self.offer) };
                self.offer_shown = if changed.is_ok() { view.offer.is_some() } else { self.offer_shown };
            }
            if let Some(text) = &view.newer {
                self.newer.set_text(text);
            }
            // Just above "Quit".
            let last = self.menu.items().len().saturating_sub(1);
            if view.newer.is_some() && !self.newer_shown {
                self.newer_shown = self.menu.insert(&self.newer, last).is_ok();
            } else if view.newer.is_none() && self.newer_shown {
                self.newer_shown = self.menu.remove(&self.newer).is_err();
            }
        }
    }

    pub fn run(send: Sender<Event>, window: Option<Window>, work: impl FnOnce(Box<dyn FnMut(View)>) + Send + 'static) -> Result<(), String> {
        #[allow(unused_mut)]
        let mut events = EventLoopBuilder::<Message>::with_user_event().build();
        #[cfg(target_os = "macos")]
        {
            use tao::platform::macos::{ActivationPolicy, EventLoopExtMacOS};
            events.set_activation_policy(ActivationPolicy::Accessory);
        }
        let (show, pressed, clicked) = (events.create_proxy(), events.create_proxy(), events.create_proxy());
        MenuEvent::set_event_handler(Some(std::sync::Arc::new(move |e| drop(pressed.send_event(Message::Pressed(e))))));
        TrayIconEvent::set_event_handler(Some(move |e| {
            let message = match e {
                TrayIconEvent::Click { rect, button: MouseButton::Left, button_state: MouseButtonState::Up, .. } => Message::Clicked(rect),
                TrayIconEvent::Enter { .. } => Message::Over(true),
                TrayIconEvent::Leave { .. } => Message::Over(false),
                _ => return,
            };
            let _ = clicked.send_event(message);
        }));
        let panel = window.clone().map(Panel::new);
        let mut work = Some(work);
        let mut parts = None;
        events.run(move |event, target, flow| {
            *flow = ControlFlow::Wait;
            match event {
                Happened::NewEvents(StartCause::Init) => {
                    // Without an icon it still watches the disk.
                    parts = Parts::new(window.is_some()).inspect_err(|e| eprintln!("byebytes-agent: no icon: {e}")).ok();
                    if let (Some(parts), Some(_)) = (&parts, &panel) {
                        parts.click_opens_panel(cfg!(windows));
                    }
                    if let Some(work) = work.take() {
                        let show = show.clone();
                        std::thread::spawn(move || work(Box::new(move |view| drop(show.send_event(Message::Show(view))))));
                    }
                }
                Happened::UserEvent(Message::Show(view)) => {
                    if let Some(parts) = &mut parts {
                        parts.show(&view);
                    }
                }
                Happened::UserEvent(Message::Over(over)) => {
                    if let (Some(parts), Some(_)) = (&parts, &panel) {
                        parts.click_opens_panel(over || cfg!(windows));
                    }
                }
                Happened::UserEvent(Message::Clicked(icon)) => {
                    if let (Some(panel), Some(place)) = (&panel, place(icon, target)) {
                        panel.click(place);
                    }
                }
                Happened::UserEvent(Message::Pressed(e)) => match e.id.as_ref() {
                    "clean" => drop(send.send(Event::Clean)),
                    "open" => window.iter().for_each(Window::open),
                    "look" => drop(send.send(Event::Scan)),
                    "update" => drop(send.send(Event::Update)),
                    "quit" => std::process::exit(0),
                    _ => {}
                },
                _ => {}
            }
        })
    }
}

/// Show the icon and run `work` beside it. Only comes back if the icon cannot even be read.
pub fn run(send: Sender<Event>, window: Option<Window>, work: impl FnOnce(Box<dyn FnMut(View)>) + Send + 'static) -> Result<(), String> {
    system::run(send, window, work)
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_icon_is_readable() {
        let (data, width, height) = super::icon().unwrap();
        assert_eq!(data.len(), (width * height * 4) as usize);
    }
}
